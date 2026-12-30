//! Runtime controller for the optional Wi-Fi TCP listener, UDP discovery broadcaster, and PIN.

use crate::auth;
use crate::discovery;
use anyhow::Result;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tracing::{debug, info, warn};

pub enum IncomingClient {
    Wifi(TcpStream),
    Usb(TcpStream),
}

#[derive(Debug, Clone)]
pub struct WifiConfig {
    pub port: u16,
    pub hostname: String,
    pub width: u16,
    pub height: u16,
    pub fps: u8,
    pub fixed_pin: Option<String>,
}

struct WifiInner {
    enabled: bool,
    pin: Option<String>,
    stop_flag: Option<Arc<AtomicBool>>,
    accept_handle: Option<JoinHandle<()>>,
    discovery_handle: Option<JoinHandle<()>>,
}

pub struct WifiController {
    cfg: WifiConfig,
    global_shutdown: Arc<AtomicBool>,
    active_session: Arc<AtomicBool>,
    tx: SyncSender<IncomingClient>,
    inner: Mutex<WifiInner>,
}

impl WifiController {
    pub fn new(
        cfg: WifiConfig,
        global_shutdown: Arc<AtomicBool>,
        active_session: Arc<AtomicBool>,
        tx: SyncSender<IncomingClient>,
    ) -> Self {
        Self {
            cfg,
            global_shutdown,
            active_session,
            tx,
            inner: Mutex::new(WifiInner {
                enabled: false,
                pin: None,
                stop_flag: None,
                accept_handle: None,
                discovery_handle: None,
            }),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.lock().map(|g| g.enabled).unwrap_or(false)
    }

    pub fn current_pin(&self) -> Option<String> {
        self.inner.lock().ok().and_then(|g| g.pin.clone())
    }

    pub fn enable(&self) -> Result<String> {
        let mut inner = self.inner.lock().unwrap();
        if inner.enabled {
            return Ok(inner.pin.clone().unwrap_or_default());
        }

        let listener = TcpListener::bind(("0.0.0.0", self.cfg.port))?;
        listener.set_nonblocking(true)?;
        let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(self.cfg.port);

        let pin = match self.cfg.fixed_pin.clone() {
            Some(p) => p,
            None => auth::generate_pin()?,
        };

        let local_stop = Arc::new(AtomicBool::new(false));

        let wifi_tx = self.tx.clone();
        let wifi_local_stop = Arc::clone(&local_stop);
        let wifi_global_shutdown = Arc::clone(&self.global_shutdown);
        let wifi_active = Arc::clone(&self.active_session);

        let accept_handle = thread::Builder::new()
            .name("miller-wifi-accept".to_string())
            .spawn(move || {
                while !wifi_local_stop.load(Ordering::Relaxed)
                    && !wifi_global_shutdown.load(Ordering::Relaxed)
                {
                    match listener.accept() {
                        Ok((stream, addr)) => {
                            if wifi_active.load(Ordering::Acquire) {
                                debug!(
                                    "ignoring Wi-Fi connection from {addr}: session already active"
                                );
                                drop(stream);
                                continue;
                            }
                            info!("incoming Wi-Fi connection from {addr}");
                            match wifi_tx.try_send(IncomingClient::Wifi(stream)) {
                                Ok(()) => {}
                                Err(TrySendError::Full(_)) => {
                                    debug!(
                                        "dropping Wi-Fi connection from {addr}: pending queue full"
                                    );
                                }
                                Err(TrySendError::Disconnected(_)) => {
                                    break;
                                }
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

        let discovery_handle = discovery::spawn_broadcaster(
            self.cfg.hostname.clone(),
            bound_port,
            self.cfg.width,
            self.cfg.height,
            self.cfg.fps,
            Arc::clone(&local_stop),
        );

        inner.enabled = true;
        inner.pin = Some(pin.clone());
        inner.stop_flag = Some(local_stop);
        inner.accept_handle = Some(accept_handle);
        inner.discovery_handle = Some(discovery_handle);

        info!(
            "Wi-Fi mode enabled on 0.0.0.0:{bound_port} — PIN: {pin} (enter this PIN in the iPad app)"
        );
        Ok(pin)
    }

    pub fn disable(&self) {
        let (stop_flag, accept_handle, discovery_handle) = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            if !inner.enabled {
                return;
            }
            inner.enabled = false;
            inner.pin = None;
            (
                inner.stop_flag.take(),
                inner.accept_handle.take(),
                inner.discovery_handle.take(),
            )
        };

        if let Some(flag) = stop_flag {
            flag.store(true, Ordering::Release);
        }
        if let Some(handle) = accept_handle {
            let _ = handle.join();
        }
        if let Some(handle) = discovery_handle {
            let _ = handle.join();
        }
        info!("Wi-Fi mode disabled (TCP listener and UDP discovery stopped)");
    }

    pub fn toggle(&self) -> Result<Option<String>> {
        if self.is_enabled() {
            self.disable();
            Ok(None)
        } else {
            self.enable().map(Some)
        }
    }

    pub fn regenerate_pin(&self) -> Result<Option<String>> {
        let mut inner = self.inner.lock().unwrap();
        if !inner.enabled {
            return Ok(None);
        }
        let pin = auth::generate_pin()?;
        inner.pin = Some(pin.clone());
        info!("Wi-Fi PIN regenerated: {pin}");
        Ok(Some(pin))
    }
}

impl Drop for WifiController {
    fn drop(&mut self) {
        self.disable();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enable_regenerate_and_disable_lifecycle() {
        let shutdown = Arc::new(AtomicBool::new(false));
        let active = Arc::new(AtomicBool::new(false));
        let (tx, _rx) = std::sync::mpsc::sync_channel::<IncomingClient>(2);

        let controller = WifiController::new(
            WifiConfig {
                port: 0,
                hostname: "TEST-HOST".to_string(),
                width: 2360,
                height: 1640,
                fps: 60,
                fixed_pin: None,
            },
            shutdown,
            active,
            tx,
        );

        assert!(!controller.is_enabled());
        assert_eq!(controller.current_pin(), None);
        assert_eq!(controller.regenerate_pin().unwrap(), None);

        let pin = controller.enable().unwrap();
        assert!(controller.is_enabled());
        assert_eq!(pin.len(), 6);
        assert!(pin.bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(controller.current_pin().as_deref(), Some(pin.as_str()));

        // Enabling while already enabled is idempotent
        assert_eq!(controller.enable().unwrap(), pin);

        let new_pin = controller.regenerate_pin().unwrap().unwrap();
        assert_eq!(new_pin.len(), 6);
        assert!(new_pin.bytes().all(|b| b.is_ascii_digit()));
        assert_eq!(controller.current_pin().as_deref(), Some(new_pin.as_str()));

        controller.disable();
        assert!(!controller.is_enabled());
        assert_eq!(controller.current_pin(), None);

        // Toggle ON then OFF
        let toggled_on = controller.toggle().unwrap();
        assert!(toggled_on.is_some());
        assert!(controller.is_enabled());

        let toggled_off = controller.toggle().unwrap();
        assert_eq!(toggled_off, None);
        assert!(!controller.is_enabled());
    }
}
