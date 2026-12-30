//! UDP LAN discovery broadcaster (`255.255.255.255:9877`).

use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tracing::{debug, warn};

pub const DISCOVERY_PORT: u16 = 9877;

pub fn format_beacon(hostname: &str, tcp_port: u16, width: u16, height: u16, fps: u8) -> String {
    let safe_host = hostname.replace('|', "_").replace(['\r', '\n'], "");
    format!("MILLER_HOST|v1|{safe_host}|{tcp_port}|{width}x{height}@{fps}")
}

pub fn spawn_broadcaster(
    hostname: String,
    tcp_port: u16,
    width: u16,
    height: u16,
    fps: u8,
    shutdown: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("miller-discovery".to_string())
        .spawn(move || {
            let socket = match UdpSocket::bind("0.0.0.0:0") {
                Ok(s) => s,
                Err(err) => {
                    warn!("failed to bind UDP discovery socket: {err}");
                    return;
                }
            };
            if let Err(err) = socket.set_broadcast(true) {
                warn!("failed to enable UDP broadcast: {err}");
                return;
            }

            let beacon = format_beacon(&hostname, tcp_port, width, height, fps);
            let target = format!("255.255.255.255:{DISCOVERY_PORT}");
            debug!("broadcasting LAN discovery beacon to {target}: {beacon}");

            while !shutdown.load(Ordering::Relaxed) {
                if let Err(err) = socket.send_to(beacon.as_bytes(), &target) {
                    debug!("UDP discovery send skipped: {err}");
                }
                for _ in 0..15 {
                    if shutdown.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        })
        .expect("spawn discovery broadcaster thread")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beacon_format() {
        let s = format_beacon("WIN11|PC", 9876, 2360, 1640, 60);
        assert_eq!(s, "MILLER_HOST|v1|WIN11_PC|9876|2360x1640@60");
    }
}
