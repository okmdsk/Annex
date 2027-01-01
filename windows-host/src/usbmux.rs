//! Pure-Rust usbmuxd v1 TCP client for Apple Mobile Device Service on Windows (`127.0.0.1:27015`).

use anyhow::{bail, Context, Result};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub const USBMUXD_ADDR: &str = "127.0.0.1:27015";
const USBMUX_VERSION_PLIST: u32 = 1;
const USBMUX_MSG_PLIST: u32 = 8;
const USBMUX_HEADER_LEN: usize = 16;
const MAX_PLIST_LEN: usize = 2 * 1024 * 1024;

const CLIENT_VERSION: &str = concat!("annex-host/", env!("CARGO_PKG_VERSION"));
const PROG_NAME: &str = "annex-host";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbDevice {
    pub device_id: u32,
    pub serial_number: Option<String>,
}

/// Converts a host-order TCP port into the network-byte-order integer expected by usbmuxd Connect.
/// Examples: 22 -> 5632, 62078 -> 32498, 9876 -> 37926.
pub fn port_to_usbmux_number(port: u16) -> u16 {
    ((port & 0x00ff) << 8) | (port >> 8)
}

fn build_usbmux_packet(tag: u32, xml_plist: &str) -> Vec<u8> {
    let body = xml_plist.as_bytes();
    let total_len = (USBMUX_HEADER_LEN + body.len()) as u32;
    let mut buf = Vec::with_capacity(total_len as usize);
    buf.extend_from_slice(&total_len.to_le_bytes());
    buf.extend_from_slice(&USBMUX_VERSION_PLIST.to_le_bytes());
    buf.extend_from_slice(&USBMUX_MSG_PLIST.to_le_bytes());
    buf.extend_from_slice(&tag.to_le_bytes());
    buf.extend_from_slice(body);
    buf
}

fn read_usbmux_plist(stream: &mut TcpStream) -> Result<String> {
    let mut hdr = [0u8; USBMUX_HEADER_LEN];
    stream
        .read_exact(&mut hdr)
        .context("reading usbmuxd response header")?;
    let total_len = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
    if total_len < USBMUX_HEADER_LEN || total_len - USBMUX_HEADER_LEN > MAX_PLIST_LEN {
        bail!("invalid usbmuxd packet length: {total_len}");
    }
    let body_len = total_len - USBMUX_HEADER_LEN;
    let mut body = vec![0u8; body_len];
    stream
        .read_exact(&mut body)
        .context("reading usbmuxd response plist")?;
    String::from_utf8(body).context("decoding usbmuxd plist UTF-8")
}

fn connect_usbmuxd() -> Result<TcpStream> {
    let addr = USBMUXD_ADDR.parse()?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(800))
        .with_context(|| format!("connecting to Apple Mobile Device Service at {USBMUXD_ADDR}"))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// Lists all USB-attached iOS/iPadOS devices currently visible to Apple Mobile Device Service.
pub fn list_usb_devices() -> Result<Vec<UsbDevice>> {
    let mut stream = connect_usbmuxd()?;
    let req = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>MessageType</key>
    <string>ListDevices</string>
    <key>ClientVersionString</key>
    <string>{CLIENT_VERSION}</string>
    <key>ProgName</key>
    <string>{PROG_NAME}</string>
</dict>
</plist>"#
    );
    let pkt = build_usbmux_packet(1, &req);
    stream.write_all(&pkt)?;
    let xml = read_usbmux_plist(&mut stream)?;
    Ok(parse_list_devices_xml(&xml))
}

/// Opens a tunneled TCP connection over USB-C to `device_port` running on `device_id`.
pub fn connect_device(device_id: u32, device_port: u16) -> Result<TcpStream> {
    let mut stream = connect_usbmuxd()?;
    let mux_port = port_to_usbmux_number(device_port);
    let req = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>MessageType</key>
    <string>Connect</string>
    <key>ClientVersionString</key>
    <string>{CLIENT_VERSION}</string>
    <key>ProgName</key>
    <string>{PROG_NAME}</string>
    <key>DeviceID</key>
    <integer>{device_id}</integer>
    <key>PortNumber</key>
    <integer>{mux_port}</integer>
</dict>
</plist>"#
    );
    let pkt = build_usbmux_packet(2, &req);
    stream.write_all(&pkt)?;
    let xml = read_usbmux_plist(&mut stream)?;

    match parse_result_number(&xml) {
        Some(0) => {
            stream.set_read_timeout(None)?;
            stream.set_write_timeout(None)?;
            stream.set_nodelay(true)?;
            Ok(stream)
        }
        Some(code) => bail!("usbmuxd Connect to device {device_id}:{device_port} failed with code {code}"),
        None => bail!("usbmuxd Connect returned unexpected plist: {xml}"),
    }
}

/// Extracts the value text of `<key>{key}</key><{tag}>VALUE</{tag}>` within a slice of XML.
fn extract_plist_value<'a>(xml: &'a str, key: &str, tag: &str) -> Option<&'a str> {
    let key_marker = format!("<key>{key}</key>");
    let key_pos = xml.find(&key_marker)?;
    let after_key = &xml[key_pos + key_marker.len()..];
    let open_tag = format!("<{tag}>");
    let close_tag = format!("</{tag}>");
    let open_pos = after_key.find(&open_tag)?;
    // Ensure there isn't another <key> before the tag we matched
    if after_key[..open_pos].contains("<key>") {
        return None;
    }
    let val_start = open_pos + open_tag.len();
    let close_pos = after_key[val_start..].find(&close_tag)?;
    Some(after_key[val_start..val_start + close_pos].trim())
}

pub fn parse_result_number(xml: &str) -> Option<i32> {
    extract_plist_value(xml, "Number", "integer")?.parse::<i32>().ok()
}

pub fn parse_list_devices_xml(xml: &str) -> Vec<UsbDevice> {
    let mut devices = Vec::new();
    let mut cursor = xml;

    // Each device entry contains a Properties dict with ConnectionType and DeviceID.
    while let Some(pos) = cursor.find("<key>Properties</key>") {
        let after = &cursor[pos + "<key>Properties</key>".len()..];
        let Some(dict_start) = after.find("<dict>") else {
            break;
        };
        let props_and_rest = &after[dict_start + "<dict>".len()..];
        let Some(dict_end) = props_and_rest.find("</dict>") else {
            break;
        };
        let props = &props_and_rest[..dict_end];
        cursor = &props_and_rest[dict_end + "</dict>".len()..];

        let conn_type = extract_plist_value(props, "ConnectionType", "string");
        if conn_type != Some("USB") {
            continue;
        }
        if let Some(id_str) = extract_plist_value(props, "DeviceID", "integer") {
            if let Ok(device_id) = id_str.parse::<u32>() {
                let serial_number =
                    extract_plist_value(props, "SerialNumber", "string").map(str::to_string);
                devices.push(UsbDevice {
                    device_id,
                    serial_number,
                });
            }
        }
    }

    devices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usbmux_port_byte_swap() {
        assert_eq!(port_to_usbmux_number(22), 5632);
        assert_eq!(port_to_usbmux_number(62078), 32498);
        assert_eq!(port_to_usbmux_number(9876), 37926);
    }

    #[test]
    fn usbmux_header_framing() {
        let body = "<plist/>";
        let pkt = build_usbmux_packet(42, body);
        let len = u32::from_le_bytes([pkt[0], pkt[1], pkt[2], pkt[3]]);
        let version = u32::from_le_bytes([pkt[4], pkt[5], pkt[6], pkt[7]]);
        let msg_type = u32::from_le_bytes([pkt[8], pkt[9], pkt[10], pkt[11]]);
        let tag = u32::from_le_bytes([pkt[12], pkt[13], pkt[14], pkt[15]]);
        assert_eq!(len as usize, 16 + body.len());
        assert_eq!(version, 1);
        assert_eq!(msg_type, 8);
        assert_eq!(tag, 42);
        assert_eq!(&pkt[16..], body.as_bytes());
    }

    #[test]
    fn parses_list_devices_and_filters_usb() {
        let sample = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>DeviceList</key>
    <array>
        <dict>
            <key>DeviceID</key>
            <integer>3</integer>
            <key>MessageType</key>
            <string>Attached</string>
            <key>Properties</key>
            <dict>
                <key>ConnectionType</key>
                <string>Network</string>
                <key>DeviceID</key>
                <integer>3</integer>
                <key>SerialNumber</key>
                <string>WIFI-ONLY-ID</string>
            </dict>
        </dict>
        <dict>
            <key>DeviceID</key>
            <integer>7</integer>
            <key>MessageType</key>
            <string>Attached</string>
            <key>Properties</key>
            <dict>
                <key>ConnectionType</key>
                <string>USB</string>
                <key>DeviceID</key>
                <integer>7</integer>
                <key>SerialNumber</key>
                <string>00008132-0011223344556677</string>
            </dict>
        </dict>
    </array>
</dict>
</plist>"#;

        let devs = parse_list_devices_xml(sample);
        assert_eq!(
            devs,
            vec![UsbDevice {
                device_id: 7,
                serial_number: Some("00008132-0011223344556677".to_string()),
            }]
        );
    }

    #[test]
    fn parses_result_number() {
        let ok_xml = "<plist><dict><key>MessageType</key><string>Result</string><key>Number</key><integer>0</integer></dict></plist>";
        let err_xml = "<plist><dict><key>MessageType</key><string>Result</string><key>Number</key><integer>3</integer></dict></plist>";
        assert_eq!(parse_result_number(ok_xml), Some(0));
        assert_eq!(parse_result_number(err_xml), Some(3));
    }
}
