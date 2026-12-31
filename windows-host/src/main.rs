mod auth;
mod capture;
mod discovery;
mod encoder;
mod i18n;
mod input;
mod protocol;
mod session;
mod tray;
mod usbmux;
mod wifi;

use anyhow::{bail, Result};
use capture::{enumerate_monitors, rescue_windows_to_primary, select_best_monitor, MonitorInfo};
use clap::{Parser, ValueEnum};
use session::{run_session, CodecPreference, SessionOptions};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tracing::{debug, info, warn};
use wifi::{IncomingClient, WifiConfig, WifiController};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum TransportMode {
    Both,
    Usb,
    Wifi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum LangArg {
    En,
    Ja,
}

impl From<LangArg> for i18n::Language {
    fn from(arg: LangArg) -> Self {
        match arg {
            LangArg::En => i18n::Language::En,
            LangArg::Ja => i18n::Language::Ja,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum CodecArg {
    Auto,
    H264,
    Hevc,
}

impl From<CodecArg> for CodecPreference {
    fn from(arg: CodecArg) -> Self {
        match arg {
            CodecArg::Auto => CodecPreference::Auto,
            CodecArg::H264 => CodecPreference::H264,
            CodecArg::Hevc => CodecPreference::Hevc,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "annex-host",
    about = "Annex Windows 11 Pro extended display host for iPad Air 11-inch (M4)"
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

    /// Target H.264/HEVC bitrate in Mbps
    #[arg(long, default_value_t = 25)]
    bitrate: u32,

    /// Video codec preference: auto (HEVC if supported, else H.264), h264, or hevc
    #[arg(long, value_enum, default_value_t = CodecArg::Auto)]
    codec: CodecArg,

    /// Transport mode: usb (default, safest), both, or wifi
    #[arg(long, value_enum, default_value_t = TransportMode::Usb)]
    mode: TransportMode,

    /// PIN required for Wi-Fi connections (or set ANNEX_PIN env var; auto-generated 6-digit PIN if omitted)
    #[arg(long)]
    pin: Option<String>,

    /// Disable remote touch/mouse input injection from iPad
    #[arg(long)]
    no_input: bool,

    /// Run silently in the Windows system tray (hide console window, log to file)
    #[arg(long)]
    tray: bool,

    /// UI language for the system tray: en or ja (defaults to saved preference or OS language; also supports ANNEX_LANG)
    #[arg(long, value_enum)]
    lang: Option<LangArg>,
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

fn init_dpi_awareness() {
    #[cfg(windows)]
    unsafe {
        // Enable Per-Monitor V2 DPI awareness so Win32 tray menus render with crisp native
        // ClearType fonts on scaled displays and DXGI/GDI report true physical pixels.
        #[link(name = "user32")]
        extern "system" {
            fn SetProcessDpiAwarenessContext(value: isize) -> i32;
        }
        const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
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
    let dir = base.join("Annex");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("annex-host.log")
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
    init_dpi_awareness();
    init_com();
    let cli = Cli::parse();

    if cli.tray {
        tray::hide_console_window();
    }
    let log_path = init_logging(cli.tray);

    let initial_lang = i18n::resolve_initial_language(
        cli.lang.map(Into::into),
        std::env::var("ANNEX_LANG").ok().as_deref(),
    );
    i18n::set_language(initial_lang);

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

    let fixed_pin: Option<String> = cli
        .pin
        .clone()
        .or_else(|| std::env::var("ANNEX_PIN").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(ref p) = fixed_pin {
        if p.chars().count() < auth::MIN_PIN_LEN {
            bail!(
                "Wi-Fi PIN must be at least {} characters",
                auth::MIN_PIN_LEN
            );
        }
    }

    let shutdown = Arc::new(AtomicBool::new(false));
    let active_session = Arc::new(AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::sync_channel::<IncomingClient>(2);

    let wifi = Arc::new(WifiController::new(
        WifiConfig {
            port: cli.port,
            hostname: hostname(),
            width: monitor.width.min(u16::MAX as u32) as u16,
            height: monitor.height.min(u16::MAX as u32) as u16,
            fps: cli.fps,
            fixed_pin,
        },
        Arc::clone(&shutdown),
        Arc::clone(&active_session),
        tx.clone(),
    ));

    if matches!(cli.mode, TransportMode::Both | TransportMode::Wifi) {
        wifi.enable()?;
    }

    // Always expose the Windows system tray GUI so users can toggle Wi-Fi and copy/regenerate PIN.
    let tray_handle = tray::spawn_tray(Arc::clone(&shutdown), log_path, Arc::clone(&wifi));
    tray::set_idle();

    // Optional USB-C (usbmuxd) auto-connect watcher
    if matches!(cli.mode, TransportMode::Both | TransportMode::Usb) {
        let usb_tx = tx.clone();
        let usb_shutdown = Arc::clone(&shutdown);
        let usb_active = Arc::clone(&active_session);
        let port = cli.port;
        info!("USB-C usbmuxd watcher active (Apple Mobile Device Service 127.0.0.1:27015 -> iPad:{port})");

        thread::Builder::new()
            .name("annex-usb-watch".to_string())
            .spawn(move || {
                while !usb_shutdown.load(Ordering::Relaxed) {
                    let mut sleep_ms = 400u64;
                    if !usb_active.load(Ordering::Relaxed) {
                        match usbmux::list_usb_devices() {
                            Ok(devices) => {
                                for dev in devices {
                                    match usbmux::connect_device(dev.device_id, port) {
                                        Ok(stream) => {
                                            info!("connected over USB-C to DeviceID={}", dev.device_id);
                                            debug!("USB-C device serial: {:?}", dev.serial_number);
                                            match usb_tx.try_send(IncomingClient::Usb(stream)) {
                                                Ok(()) => {}
                                                Err(std::sync::mpsc::TrySendError::Full(_)) => {}
                                                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                                                    return;
                                                }
                                            }
                                            break;
                                        }
                                        Err(_) => {
                                            // iPad app may not be open yet; keep polling silently.
                                        }
                                    }
                                }
                            }
                            Err(_) => {
                                sleep_ms = 1000;
                            }
                        }
                    }
                    thread::sleep(Duration::from_millis(sleep_ms));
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

        let (stream, label, auth_pin) = match incoming {
            IncomingClient::Wifi(s) => {
                let Some(pin) = wifi.current_pin() else {
                    debug!("dropping queued Wi-Fi connection: Wi-Fi mode is now disabled");
                    drop(s);
                    continue;
                };
                (s, "Wi-Fi", Some(pin))
            }
            IncomingClient::Usb(s) => (s, "USB-C", None),
        };

        active_session.store(true, Ordering::Release);
        tray::set_connected(label);
        let opts = SessionOptions {
            monitor: monitor.clone(),
            fps: cli.fps,
            bitrate_kbps: cli.bitrate.saturating_mul(1000),
            enable_input: !cli.no_input,
            auth_pin,
            codec_preference: cli.codec.into(),
            transport_label: label,
        };
        if let Err(err) = run_session(stream, opts, Arc::clone(&shutdown)) {
            warn!("[{label}] session ended with error: {err:#}");
        }
        active_session.store(false, Ordering::Release);
        tray::set_idle();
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
    wifi.disable();
    tray::shutdown_tray();
    let _ = tray_handle.join();
    Ok(())
}
