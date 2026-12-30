mod capture;
mod discovery;
mod encoder;
mod input;
mod protocol;
mod session;
mod tray;
mod usbmux;

use anyhow::{bail, Result};
use capture::{enumerate_monitors, rescue_windows_to_primary, select_best_monitor, MonitorInfo};
use clap::{Parser, ValueEnum};
use session::{run_session, SessionOptions};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tracing::{info, warn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum TransportMode {
    Both,
    Usb,
    Wifi,
}

#[derive(Debug, Parser)]
#[command(
    name = "miller-host",
    about = "Miller Windows 11 Pro extended display host for iPad Air 11-inch (M4)"
)]
struct Cli {
    /// List all attached monitors and exit
    #[arg(long)]
    list_monitors: bool,

    /// Monitor index to stream (defaults to extended iPad Air 11-inch display)
    #[arg(long)]
    monitor: Option<usize>,

    /// TCP port used for both Wi-Fi listener and USB-C usbmuxd tunnel
    #[arg(long, default_value_t = 9876)]
    port: u16,

    /// Target stream frame rate
    #[arg(long, default_value_t = 60)]
    fps: u8,

    /// Target H.264 bitrate in Mbps
    #[arg(long, default_value_t = 25)]
    bitrate: u32,

    /// Transport mode: both, usb, or wifi
    #[arg(long, value_enum, default_value_t = TransportMode::Both)]
    mode: TransportMode,

    /// Disable remote touch/mouse input injection from iPad
    #[arg(long)]
    no_input: bool,

    /// Run silently in the Windows system tray (hide console window, log to file)
    #[arg(long)]
    tray: bool,
}

enum IncomingClient {
    Wifi(TcpStream),
    Usb(TcpStream),
}

fn hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "WINDOWS-HOST".to_string())
}

fn pick_monitor(monitors: &[MonitorInfo], requested: Option<usize>) -> Result<MonitorInfo> {
    let Some(idx) = select_best_monitor(monitors, requested) else {
        bail!("no suitable monitor found (check --list-monitors)");
    };
    monitors
        .iter()
        .find(|m| m.index == idx)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("monitor index {idx} not found"))
}

fn init_com() {
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
    }
}

fn default_log_path() -> std::path::PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join("Miller");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("miller-host.log")
}

fn init_logging(tray_mode: bool) -> std::path::PathBuf {
    let log_path = default_log_path();
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));

    if tray_mode {
        if let Ok(file) = std::fs::File::create(&log_path) {
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(file))
                .init();
            return log_path;
        }
    }

    tracing_subscriber::fmt().with_env_filter(filter).init();
    log_path
}

fn main() -> Result<()> {
    init_com();
    let cli = Cli::parse();

    if cli.tray {
        tray::hide_console_window();
    }
    let log_path = init_logging(cli.tray);

    let monitors = enumerate_monitors()?;

    if cli.list_monitors {
        println!("Detected monitors:");
        for m in &monitors {
            let role = if m.is_primary { "Primary" } else { "Extended" };
            println!(
                "  [{}] {}  {}x{}  pos=({}, {})  [{}]",
                m.index, m.name, m.width, m.height, m.left, m.top, role
            );
        }
        return Ok(());
    }

    let monitor = pick_monitor(&monitors, cli.monitor)?;
    info!(
        "selected monitor [{}] {} ({}x{}, primary={})",
        monitor.index, monitor.name, monitor.width, monitor.height, monitor.is_primary
    );

    let shutdown = Arc::new(AtomicBool::new(false));
    let _tray_handle = if cli.tray {
        Some(tray::spawn_tray(Arc::clone(&shutdown), log_path))
    } else {
        None
    };
    let (tx, rx) = std::sync::mpsc::channel::<IncomingClient>();

    // Optional Wi-Fi listener + UDP LAN discovery broadcaster
    let _discovery_handle = if matches!(cli.mode, TransportMode::Both | TransportMode::Wifi) {
        let listener = TcpListener::bind(("0.0.0.0", cli.port))?;
        listener.set_nonblocking(true)?;
        info!("Wi-Fi TCP listener ready on 0.0.0.0:{}", cli.port);

        let wifi_tx = tx.clone();
        let wifi_shutdown = Arc::clone(&shutdown);
        thread::Builder::new()
            .name("miller-wifi-accept".to_string())
            .spawn(move || {
                while !wifi_shutdown.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, addr)) => {
                            info!("incoming Wi-Fi connection from {addr}");
                            if wifi_tx.send(IncomingClient::Wifi(stream)).is_err() {
                                break;
                            }
                        }
                        Err(ref err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(100));
                        }
                        Err(err) => {
                            warn!("Wi-Fi accept error: {err}");
                            thread::sleep(Duration::from_millis(250));
                        }
                    }
                }
            })?;

        Some(discovery::spawn_broadcaster(
            hostname(),
            cli.port,
            monitor.width.min(u16::MAX as u32) as u16,
            monitor.height.min(u16::MAX as u32) as u16,
            cli.fps,
            Arc::clone(&shutdown),
        ))
    } else {
        None
    };

    // Optional USB-C (usbmuxd) auto-connect watcher
    let active_session = Arc::new(AtomicBool::new(false));
    if matches!(cli.mode, TransportMode::Both | TransportMode::Usb) {
        let usb_tx = tx.clone();
        let usb_shutdown = Arc::clone(&shutdown);
        let usb_active = Arc::clone(&active_session);
        let port = cli.port;
        info!("USB-C usbmuxd watcher active (Apple Mobile Device Service 127.0.0.1:27015 -> iPad:{port})");

        thread::Builder::new()
            .name("miller-usb-watch".to_string())
            .spawn(move || {
                while !usb_shutdown.load(Ordering::Relaxed) {
                    if !usb_active.load(Ordering::Relaxed) {
                        if let Ok(devices) = usbmux::list_usb_devices() {
                            for dev in devices {
                                match usbmux::connect_device(dev.device_id, port) {
                                    Ok(stream) => {
                                        info!(
                                            "connected over USB-C to DeviceID={} ({:?})",
                                            dev.device_id, dev.serial_number
                                        );
                                        if usb_tx.send(IncomingClient::Usb(stream)).is_err() {
                                            return;
                                        }
                                        break;
                                    }
                                    Err(_) => {
                                        // iPad app may not be open yet; keep polling silently.
                                    }
                                }
                            }
                        }
                    }
                    thread::sleep(Duration::from_millis(1500));
                }
            })?;
    }

    drop(tx);
    info!("waiting for iPad Air 11-inch (M4) connection (mode: {:?})...", cli.mode);

    while !shutdown.load(Ordering::Relaxed) {
        let incoming = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(c) => c,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };

        let (stream, label) = match incoming {
            IncomingClient::Wifi(s) => (s, "Wi-Fi"),
            IncomingClient::Usb(s) => (s, "USB-C"),
        };

        active_session.store(true, Ordering::Release);
        tray::update_status(&format!("Miller Display Host — {label} 接続中"));
        let opts = SessionOptions {
            monitor: monitor.clone(),
            fps: cli.fps,
            bitrate_kbps: cli.bitrate.saturating_mul(1000),
            enable_input: !cli.no_input,
            transport_label: label,
        };
        if let Err(err) = run_session(stream, opts, Arc::clone(&shutdown)) {
            warn!("[{label}] session ended with error: {err:#}");
        }
        active_session.store(false, Ordering::Release);
        tray::update_status("Miller Display Host — 待機中");
        if !monitor.is_primary {
            if let Ok(current_monitors) = enumerate_monitors() {
                if let Some(m) = current_monitors
                    .into_iter()
                    .find(|m| m.name == monitor.name || !m.is_primary)
                {
                    rescue_windows_to_primary(m.rect());
                }
            } else {
                rescue_windows_to_primary(monitor.rect());
            }
        }
        info!("ready for next connection...");
    }

    if !monitor.is_primary {
        if let Ok(current_monitors) = enumerate_monitors() {
            for m in current_monitors.into_iter().filter(|m| !m.is_primary) {
                rescue_windows_to_primary(m.rect());
            }
        }
    }
    shutdown.store(true, Ordering::Release);
    Ok(())
}
