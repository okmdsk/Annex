//! AnnexWire v1 binary framing protocol (big-endian).
//! Must stay byte-for-byte identical with `ipad-client/AnnexCore/Sources/AnnexCore/WireProtocol.swift`.

use anyhow::{bail, Context, Result};
use std::io::{Read, Write};

pub const MAGIC: [u8; 4] = *b"ANX1";
pub const HEADER_LEN: usize = 20;
pub const MAX_PAYLOAD_LEN: usize = 16 * 1024 * 1024; // 16 MiB
pub const MAX_CONTROL_PAYLOAD_LEN: usize = 64 * 1024; // 64 KiB

pub const CODEC_H264_ANNEXB: u8 = 0;
pub const CODEC_HEVC_ANNEXB: u8 = 1;

pub const HELLO_FLAG_SUPPORTS_HEVC: u8 = 0x01;
pub const HELLO_FLAG_SUPPORTS_CURSOR: u8 = 0x02;

pub const VIDEO_FLAG_KEYFRAME: u8 = 0x01;
pub const VIDEO_FLAG_HAS_SPS_PPS: u8 = 0x02;

pub const CURSOR_FORMAT_BGRA_ALPHA: u8 = 0;
pub const CURSOR_FORMAT_BGRA_MASKED: u8 = 1;
pub const MAX_CURSOR_DIM: u16 = 256;

pub const AUTH_STATUS_OK: u8 = 0;
pub const AUTH_STATUS_FAILED: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MessageType {
    Hello = 0x01,
    StreamConfig = 0x02,
    VideoFrame = 0x03,
    InputEvent = 0x04,
    Ping = 0x05,
    Pong = 0x06,
    RequestKeyframe = 0x07,
    AuthChallenge = 0x08,
    AuthResponse = 0x09,
    AuthResult = 0x0A,
    CursorShape = 0x0B,
    CursorPos = 0x0C,
}

impl TryFrom<u8> for MessageType {
    type Error = anyhow::Error;

    fn try_from(value: u8) -> Result<Self> {
        match value {
            0x01 => Ok(Self::Hello),
            0x02 => Ok(Self::StreamConfig),
            0x03 => Ok(Self::VideoFrame),
            0x04 => Ok(Self::InputEvent),
            0x05 => Ok(Self::Ping),
            0x06 => Ok(Self::Pong),
            0x07 => Ok(Self::RequestKeyframe),
            0x08 => Ok(Self::AuthChallenge),
            0x09 => Ok(Self::AuthResponse),
            0x0A => Ok(Self::AuthResult),
            0x0B => Ok(Self::CursorShape),
            0x0C => Ok(Self::CursorPos),
            other => bail!("unknown AnnexWire message type: 0x{other:02x}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub msg_type: MessageType,
    pub flags: u8,
    pub timestamp_us: u64,
    pub payload: Vec<u8>,
}

impl Packet {
    pub fn new(msg_type: MessageType, flags: u8, timestamp_us: u64, payload: Vec<u8>) -> Self {
        Self {
            msg_type,
            flags,
            timestamp_us,
            payload,
        }
    }

    pub fn encode_header(&self) -> Result<[u8; HEADER_LEN]> {
        if self.payload.len() > MAX_PAYLOAD_LEN {
            bail!(
                "payload length {} exceeds limit {}",
                self.payload.len(),
                MAX_PAYLOAD_LEN
            );
        }
        let mut h = [0u8; HEADER_LEN];
        h[0..4].copy_from_slice(&MAGIC);
        h[4] = self.msg_type as u8;
        h[5] = self.flags;
        h[6..8].copy_from_slice(&0u16.to_be_bytes());
        h[8..16].copy_from_slice(&self.timestamp_us.to_be_bytes());
        h[16..20].copy_from_slice(&(self.payload.len() as u32).to_be_bytes());
        Ok(h)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let header = self.encode_header()?;
        let mut out = Vec::with_capacity(HEADER_LEN + self.payload.len());
        out.extend_from_slice(&header);
        out.extend_from_slice(&self.payload);
        Ok(out)
    }

    pub fn write_to<W: Write>(&self, writer: &mut W) -> Result<()> {
        let header = self.encode_header()?;
        writer.write_all(&header)?;
        if !self.payload.is_empty() {
            writer.write_all(&self.payload)?;
        }
        Ok(())
    }

    pub fn decode_from_reader<R: Read>(reader: &mut R) -> Result<Self> {
        Self::decode_from_reader_with_limit(reader, MAX_PAYLOAD_LEN)
    }

    pub fn decode_from_reader_with_limit<R: Read>(
        reader: &mut R,
        max_payload_len: usize,
    ) -> Result<Self> {
        let mut h = [0u8; HEADER_LEN];
        reader.read_exact(&mut h).context("reading packet header")?;

        if h[0..4] != MAGIC {
            bail!(
                "invalid magic bytes: {:02x} {:02x} {:02x} {:02x}",
                h[0],
                h[1],
                h[2],
                h[3]
            );
        }

        let msg_type = MessageType::try_from(h[4])?;
        let flags = h[5];
        let timestamp_us = u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]);
        let payload_len = u32::from_be_bytes([h[16], h[17], h[18], h[19]]) as usize;

        if payload_len > max_payload_len {
            bail!(
                "incoming payload length {} exceeds limit {}",
                payload_len,
                max_payload_len
            );
        }

        let mut payload = vec![0u8; payload_len];
        if payload_len > 0 {
            reader
                .read_exact(&mut payload)
                .context("reading packet payload")?;
        }

        Ok(Self {
            msg_type,
            flags,
            timestamp_us,
            payload,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloPayload {
    pub width: u16,
    pub height: u16,
    pub fps: u8,
    pub codec: u8,
    pub device_name: String,
}

impl HelloPayload {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let name_bytes = self.device_name.as_bytes();
        if name_bytes.len() > u16::MAX as usize {
            bail!("device name too long: {} bytes", name_bytes.len());
        }
        let mut out = Vec::with_capacity(8 + name_bytes.len());
        out.extend_from_slice(&self.width.to_be_bytes());
        out.extend_from_slice(&self.height.to_be_bytes());
        out.push(self.fps);
        out.push(self.codec);
        out.extend_from_slice(&(name_bytes.len() as u16).to_be_bytes());
        out.extend_from_slice(name_bytes);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 8 {
            bail!("Hello payload too short: {} bytes", bytes.len());
        }
        let width = u16::from_be_bytes([bytes[0], bytes[1]]);
        let height = u16::from_be_bytes([bytes[2], bytes[3]]);
        let fps = bytes[4];
        let codec = bytes[5];
        let name_len = u16::from_be_bytes([bytes[6], bytes[7]]) as usize;
        if bytes.len() != 8 + name_len {
            bail!(
                "Hello payload length mismatch: expected {}, got {}",
                8 + name_len,
                bytes.len()
            );
        }
        let device_name = String::from_utf8(bytes[8..].to_vec()).context("Hello device_name UTF-8")?;
        Ok(Self {
            width,
            height,
            fps,
            codec,
            device_name,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamConfigPayload {
    pub width: u16,
    pub height: u16,
    pub fps: u8,
    pub codec: u8,
    pub bitrate_kbps: u32,
    pub monitor_index: u8,
    pub monitor_name: String,
}

impl StreamConfigPayload {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let name_bytes = self.monitor_name.as_bytes();
        if name_bytes.len() > u16::MAX as usize {
            bail!("monitor name too long: {} bytes", name_bytes.len());
        }
        let mut out = Vec::with_capacity(13 + name_bytes.len());
        out.extend_from_slice(&self.width.to_be_bytes());
        out.extend_from_slice(&self.height.to_be_bytes());
        out.push(self.fps);
        out.push(self.codec);
        out.extend_from_slice(&self.bitrate_kbps.to_be_bytes());
        out.push(self.monitor_index);
        out.extend_from_slice(&(name_bytes.len() as u16).to_be_bytes());
        out.extend_from_slice(name_bytes);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 13 {
            bail!("StreamConfig payload too short: {} bytes", bytes.len());
        }
        let width = u16::from_be_bytes([bytes[0], bytes[1]]);
        let height = u16::from_be_bytes([bytes[2], bytes[3]]);
        let fps = bytes[4];
        let codec = bytes[5];
        let bitrate_kbps = u32::from_be_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]);
        let monitor_index = bytes[10];
        let name_len = u16::from_be_bytes([bytes[11], bytes[12]]) as usize;
        if bytes.len() != 13 + name_len {
            bail!(
                "StreamConfig payload length mismatch: expected {}, got {}",
                13 + name_len,
                bytes.len()
            );
        }
        let monitor_name =
            String::from_utf8(bytes[13..].to_vec()).context("StreamConfig monitor_name UTF-8")?;
        Ok(Self {
            width,
            height,
            fps,
            codec,
            bitrate_kbps,
            monitor_index,
            monitor_name,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum InputEventKind {
    Move = 1,
    Down = 2,
    Up = 3,
    Scroll = 4,
}

impl TryFrom<u8> for InputEventKind {
    type Error = anyhow::Error;

    fn try_from(value: u8) -> Result<Self> {
        match value {
            1 => Ok(Self::Move),
            2 => Ok(Self::Down),
            3 => Ok(Self::Up),
            4 => Ok(Self::Scroll),
            other => bail!("unknown InputEventKind: {other}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputEventPayload {
    pub kind: InputEventKind,
    pub x: u16,
    pub y: u16,
    pub arg1: i16,
    pub arg2: i16,
}

impl InputEventPayload {
    pub const ENCODED_LEN: usize = 9;

    pub fn encode(&self) -> [u8; Self::ENCODED_LEN] {
        let mut out = [0u8; Self::ENCODED_LEN];
        out[0] = self.kind as u8;
        out[1..3].copy_from_slice(&self.x.to_be_bytes());
        out[3..5].copy_from_slice(&self.y.to_be_bytes());
        out[5..7].copy_from_slice(&self.arg1.to_be_bytes());
        out[7..9].copy_from_slice(&self.arg2.to_be_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != Self::ENCODED_LEN {
            bail!(
                "InputEvent payload must be {} bytes, got {}",
                Self::ENCODED_LEN,
                bytes.len()
            );
        }
        let kind = InputEventKind::try_from(bytes[0])?;
        let x = u16::from_be_bytes([bytes[1], bytes[2]]);
        let y = u16::from_be_bytes([bytes[3], bytes[4]]);
        let arg1 = i16::from_be_bytes([bytes[5], bytes[6]]);
        let arg2 = i16::from_be_bytes([bytes[7], bytes[8]]);
        Ok(Self {
            kind,
            x,
            y,
            arg1,
            arg2,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthResultPayload {
    pub status: u8,
    pub message: String,
}

impl AuthResultPayload {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let msg_bytes = self.message.as_bytes();
        if msg_bytes.len() > u16::MAX as usize {
            bail!("auth result message too long: {} bytes", msg_bytes.len());
        }
        let mut out = Vec::with_capacity(3 + msg_bytes.len());
        out.push(self.status);
        out.extend_from_slice(&(msg_bytes.len() as u16).to_be_bytes());
        out.extend_from_slice(msg_bytes);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 3 {
            bail!("AuthResult payload too short: {} bytes", bytes.len());
        }
        let status = bytes[0];
        let msg_len = u16::from_be_bytes([bytes[1], bytes[2]]) as usize;
        if bytes.len() != 3 + msg_len {
            bail!(
                "AuthResult payload length mismatch: expected {}, got {}",
                3 + msg_len,
                bytes.len()
            );
        }
        let message =
            String::from_utf8(bytes[3..].to_vec()).context("AuthResult message UTF-8")?;
        Ok(Self { status, message })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorShapePayload {
    pub width: u16,
    pub height: u16,
    pub hotspot_x: i16,
    pub hotspot_y: i16,
    pub format: u8,
    pub pixels: Vec<u8>,
}

impl CursorShapePayload {
    pub const HEADER_LEN: usize = 9;

    fn validate_dims_and_format(width: u16, height: u16, format: u8) -> Result<usize> {
        if width == 0 || height == 0 || width > MAX_CURSOR_DIM || height > MAX_CURSOR_DIM {
            bail!(
                "invalid cursor dimensions: {}x{} (must be 1..={})",
                width,
                height,
                MAX_CURSOR_DIM
            );
        }
        if format > CURSOR_FORMAT_BGRA_MASKED {
            bail!("invalid cursor format: {format}");
        }
        Ok((width as usize) * (height as usize) * 4)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let expected = Self::validate_dims_and_format(self.width, self.height, self.format)?;
        if self.pixels.len() != expected {
            bail!(
                "CursorShape pixel length mismatch: expected {}, got {}",
                expected,
                self.pixels.len()
            );
        }
        let mut out = Vec::with_capacity(Self::HEADER_LEN + expected);
        out.extend_from_slice(&self.width.to_be_bytes());
        out.extend_from_slice(&self.height.to_be_bytes());
        out.extend_from_slice(&self.hotspot_x.to_be_bytes());
        out.extend_from_slice(&self.hotspot_y.to_be_bytes());
        out.push(self.format);
        out.extend_from_slice(&self.pixels);
        Ok(out)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < Self::HEADER_LEN {
            bail!("CursorShape payload too short: {} bytes", bytes.len());
        }
        let width = u16::from_be_bytes([bytes[0], bytes[1]]);
        let height = u16::from_be_bytes([bytes[2], bytes[3]]);
        let hotspot_x = i16::from_be_bytes([bytes[4], bytes[5]]);
        let hotspot_y = i16::from_be_bytes([bytes[6], bytes[7]]);
        let format = bytes[8];
        let expected = Self::validate_dims_and_format(width, height, format)?;
        if bytes.len() != Self::HEADER_LEN + expected {
            bail!(
                "CursorShape payload length mismatch: expected {}, got {}",
                Self::HEADER_LEN + expected,
                bytes.len()
            );
        }
        Ok(Self {
            width,
            height,
            hotspot_x,
            hotspot_y,
            format,
            pixels: bytes[Self::HEADER_LEN..].to_vec(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorPosPayload {
    pub visible: bool,
    pub x: i16,
    pub y: i16,
}

impl CursorPosPayload {
    pub const ENCODED_LEN: usize = 5;

    pub fn encode(&self) -> [u8; Self::ENCODED_LEN] {
        let mut out = [0u8; Self::ENCODED_LEN];
        out[0] = u8::from(self.visible);
        out[1..3].copy_from_slice(&self.x.to_be_bytes());
        out[3..5].copy_from_slice(&self.y.to_be_bytes());
        out
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != Self::ENCODED_LEN {
            bail!(
                "CursorPos payload must be {} bytes, got {}",
                Self::ENCODED_LEN,
                bytes.len()
            );
        }
        Ok(Self {
            visible: bytes[0] != 0,
            x: i16::from_be_bytes([bytes[1], bytes[2]]),
            y: i16::from_be_bytes([bytes[3], bytes[4]]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn packet_header_and_roundtrip() {
        let pkt = Packet::new(MessageType::Ping, 0x03, 0x0102_0304_0506_0708, vec![0xAA, 0xBB]);
        let encoded = pkt.encode().unwrap();
        assert_eq!(&encoded[0..4], b"ANX1");
        assert_eq!(encoded[4], 0x05);
        assert_eq!(encoded[5], 0x03);
        assert_eq!(&encoded[6..8], &[0x00, 0x00]);
        assert_eq!(&encoded[8..16], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(&encoded[16..20], &[0, 0, 0, 2]);
        assert_eq!(&encoded[20..22], &[0xAA, 0xBB]);

        let decoded = Packet::decode_from_reader(&mut Cursor::new(encoded)).unwrap();
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn hello_roundtrip() {
        let hello = HelloPayload {
            width: 2360,
            height: 1640,
            fps: 60,
            codec: CODEC_H264_ANNEXB,
            device_name: "iPad Air 11-inch (M4)".to_string(),
        };
        let bytes = hello.encode().unwrap();
        assert_eq!(&bytes[0..2], &[0x09, 0x38]); // 2360
        assert_eq!(&bytes[2..4], &[0x06, 0x68]); // 1640
        assert_eq!(bytes[4], 60);
        assert_eq!(bytes[5], 0);
        let decoded = HelloPayload::decode(&bytes).unwrap();
        assert_eq!(decoded, hello);
    }

    #[test]
    fn stream_config_roundtrip() {
        let cfg = StreamConfigPayload {
            width: 2360,
            height: 1640,
            fps: 60,
            codec: CODEC_H264_ANNEXB,
            bitrate_kbps: 25_000,
            monitor_index: 1,
            monitor_name: r"\\.\DISPLAY2".to_string(),
        };
        let bytes = cfg.encode().unwrap();
        let decoded = StreamConfigPayload::decode(&bytes).unwrap();
        assert_eq!(decoded, cfg);
    }

    #[test]
    fn input_event_wire_bytes() {
        let ev = InputEventPayload {
            kind: InputEventKind::Scroll,
            x: 32768,
            y: 16384,
            arg1: -120,
            arg2: 240,
        };
        let bytes = ev.encode();
        assert_eq!(bytes.len(), 9);
        assert_eq!(bytes[0], 4);
        assert_eq!(&bytes[1..3], &[0x80, 0x00]);
        assert_eq!(&bytes[3..5], &[0x40, 0x00]);
        let decoded = InputEventPayload::decode(&bytes).unwrap();
        assert_eq!(decoded, ev);
    }

    #[test]
    fn rejects_invalid_magic_and_oversized_payload() {
        let mut bad = [0u8; HEADER_LEN];
        bad[0..4].copy_from_slice(b"NOPE");
        assert!(Packet::decode_from_reader(&mut Cursor::new(bad)).is_err());

        let mut big = [0u8; HEADER_LEN];
        big[0..4].copy_from_slice(&MAGIC);
        big[4] = MessageType::VideoFrame as u8;
        big[16..20].copy_from_slice(&((MAX_PAYLOAD_LEN + 1) as u32).to_be_bytes());
        assert!(Packet::decode_from_reader(&mut Cursor::new(big)).is_err());

        let mut big_ctrl = [0u8; HEADER_LEN];
        big_ctrl[0..4].copy_from_slice(&MAGIC);
        big_ctrl[4] = MessageType::Hello as u8;
        big_ctrl[16..20].copy_from_slice(&((MAX_CONTROL_PAYLOAD_LEN + 1) as u32).to_be_bytes());
        assert!(
            Packet::decode_from_reader_with_limit(&mut Cursor::new(big_ctrl), MAX_CONTROL_PAYLOAD_LEN)
                .is_err()
        );
    }

    #[test]
    fn auth_result_roundtrip() {
        for (status, msg) in [(AUTH_STATUS_OK, "OK"), (AUTH_STATUS_FAILED, "Invalid PIN")] {
            let res = AuthResultPayload {
                status,
                message: msg.to_string(),
            };
            let bytes = res.encode().unwrap();
            assert_eq!(bytes[0], status);
            let decoded = AuthResultPayload::decode(&bytes).unwrap();
            assert_eq!(decoded, res);
        }
    }

    #[test]
    fn cursor_shape_roundtrip() {
        let shape = CursorShapePayload {
            width: 2,
            height: 2,
            hotspot_x: 1,
            hotspot_y: -1,
            format: CURSOR_FORMAT_BGRA_MASKED,
            pixels: vec![
                0, 0, 0, 255, // opaque black
                255, 255, 255, 255, // opaque white
                255, 255, 255, 128, // XOR
                0, 0, 0, 0, // transparent
            ],
        };
        let bytes = shape.encode().unwrap();
        assert_eq!(bytes.len(), 9 + 16);
        assert_eq!(&bytes[0..2], &[0x00, 0x02]);
        assert_eq!(&bytes[2..4], &[0x00, 0x02]);
        assert_eq!(&bytes[4..6], &[0x00, 0x01]);
        assert_eq!(&bytes[6..8], &[0xFF, 0xFF]);
        assert_eq!(bytes[8], CURSOR_FORMAT_BGRA_MASKED);
        let decoded = CursorShapePayload::decode(&bytes).unwrap();
        assert_eq!(decoded, shape);
    }

    #[test]
    fn cursor_shape_rejects_invalid_size() {
        let zero = CursorShapePayload {
            width: 0,
            height: 2,
            hotspot_x: 0,
            hotspot_y: 0,
            format: CURSOR_FORMAT_BGRA_ALPHA,
            pixels: vec![],
        };
        assert!(zero.encode().is_err());

        let too_big = CursorShapePayload {
            width: MAX_CURSOR_DIM + 1,
            height: 1,
            hotspot_x: 0,
            hotspot_y: 0,
            format: CURSOR_FORMAT_BGRA_ALPHA,
            pixels: vec![0u8; ((MAX_CURSOR_DIM + 1) as usize) * 4],
        };
        assert!(too_big.encode().is_err());

        let bad_fmt = CursorShapePayload {
            width: 1,
            height: 1,
            hotspot_x: 0,
            hotspot_y: 0,
            format: 9,
            pixels: vec![0u8; 4],
        };
        assert!(bad_fmt.encode().is_err());

        let wrong_len = CursorShapePayload {
            width: 2,
            height: 2,
            hotspot_x: 0,
            hotspot_y: 0,
            format: CURSOR_FORMAT_BGRA_ALPHA,
            pixels: vec![0u8; 8],
        };
        assert!(wrong_len.encode().is_err());
        assert!(CursorShapePayload::decode(&[0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 2]).is_err());
    }

    #[test]
    fn cursor_pos_roundtrip() {
        let pos = CursorPosPayload {
            visible: true,
            x: 1234,
            y: -12,
        };
        let bytes = pos.encode();
        assert_eq!(bytes.len(), 5);
        assert_eq!(bytes[0], 1);
        assert_eq!(&bytes[1..3], &1234i16.to_be_bytes());
        assert_eq!(&bytes[3..5], &(-12i16).to_be_bytes());
        let decoded = CursorPosPayload::decode(&bytes).unwrap();
        assert_eq!(decoded, pos);

        let hidden = CursorPosPayload {
            visible: false,
            x: 0,
            y: 0,
        };
        assert_eq!(CursorPosPayload::decode(&hidden.encode()).unwrap(), hidden);
        assert!(CursorPosPayload::decode(&[0, 1, 2, 3]).is_err());
    }
}
