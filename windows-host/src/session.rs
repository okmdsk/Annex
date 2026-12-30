//! Runs a single MillerWire v1 streaming session over USB-C (`usbmuxd`) or Wi-Fi TCP.

use crate::capture::{DesktopCapturer, MonitorInfo};
use crate::encoder::H264Encoder;
use crate::input::InputInjector;
use crate::protocol::{
    HelloPayload, InputEventPayload, MessageType, Packet, StreamConfigPayload, CODEC_H264_ANNEXB,
    VIDEO_FLAG_HAS_SPS_PPS, VIDEO_FLAG_KEYFRAME,
};
use anyhow::{Context, Result};
use std::io::BufWriter;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

pub struct SessionOptions {
    pub monitor: MonitorInfo,
    pub fps: u8,
    pub bitrate_kbps: u32,
    pub enable_input: bool,
    pub transport_label: &'static str,
}

fn monotonic_us(start: Instant) -> u64 {
    start.elapsed().as_micros() as u64
}

pub fn run_session(
    stream: TcpStream,
    opts: SessionOptions,
    global_shutdown: Arc<AtomicBool>,
) -> Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;

    let mut read_stream = stream.try_clone().context("cloning TCP stream for reader")?;
    let writer = Arc::new(Mutex::new(BufWriter::with_capacity(
        256 * 1024,
        stream,
    )));
    let session_start = Instant::now();

    // 1. Receive Hello from iPad client
    let hello_pkt = Packet::decode_from_reader(&mut read_stream).context("waiting for Hello")?;
    let hello = if hello_pkt.msg_type == MessageType::Hello {
        HelloPayload::decode(&hello_pkt.payload)?
    } else {
        anyhow::bail!("expected Hello (0x01), got {:?}", hello_pkt.msg_type);
    };
    info!(
        "[{}] client connected: {} (requested {}x{} @ {}fps)",
        opts.transport_label, hello.device_name, hello.width, hello.height, hello.fps
    );

    // 2. Initialize DXGI capture & H.264 encoder
    let req_w = if hello.width > 0 {
        hello.width as u32
    } else {
        opts.monitor.width
    };
    let req_h = if hello.height > 0 {
        hello.height as u32
    } else {
        opts.monitor.height
    };
    let target_fps = if opts.fps > 0 { opts.fps } else { hello.fps.max(30) };

    let mut capturer = DesktopCapturer::new(opts.monitor.clone(), req_w, req_h)?;
    let (out_w, out_h) = capturer.output_size();
    let mut encoder = H264Encoder::new(out_w, out_h, target_fps as u32, opts.bitrate_kbps)?;

    // 3. Send StreamConfig back to client
    let cfg = StreamConfigPayload {
        width: out_w as u16,
        height: out_h as u16,
        fps: target_fps,
        codec: CODEC_H264_ANNEXB,
        bitrate_kbps: opts.bitrate_kbps,
        monitor_index: opts.monitor.index as u8,
        monitor_name: opts.monitor.name.clone(),
    };
    let cfg_pkt = Packet::new(
        MessageType::StreamConfig,
        0,
        monotonic_us(session_start),
        cfg.encode()?,
    );
    {
        use std::io::Write;
        let mut w = writer.lock().unwrap();
        cfg_pkt.write_to(&mut *w)?;
        w.flush()?;
    }

    // 4. Spawn input & control reader thread
    let session_alive = Arc::new(AtomicBool::new(true));
    let keyframe_requested = Arc::new(AtomicBool::new(true)); // Force IDR on first frame

    let reader_alive = Arc::clone(&session_alive);
    let reader_shutdown = Arc::clone(&global_shutdown);
    let reader_kf = Arc::clone(&keyframe_requested);
    let reader_writer = Arc::clone(&writer);
    let injector = InputInjector::new(capturer.monitor().rect());
    let enable_input = opts.enable_input;

    read_stream.set_read_timeout(Some(Duration::from_millis(250)))?;
    let reader_handle = thread::Builder::new()
        .name("miller-ctrl-rx".to_string())
        .spawn(move || {
            while reader_alive.load(Ordering::Relaxed)
                && !reader_shutdown.load(Ordering::Relaxed)
            {
                let pkt = match Packet::decode_from_reader(&mut read_stream) {
                    Ok(p) => p,
                    Err(err) => {
                        let is_timeout = err
                            .chain()
                            .filter_map(|e| e.downcast_ref::<std::io::Error>())
                            .any(|io_err| {
                                matches!(
                                    io_err.kind(),
                                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                                )
                            });
                        if is_timeout {
                            continue;
                        }
                        debug!("control reader closed: {err}");
                        break;
                    }
                };

                match pkt.msg_type {
                    MessageType::InputEvent => {
                        if enable_input {
                            if let Ok(ev) = InputEventPayload::decode(&pkt.payload) {
                                if let Err(err) = injector.inject(ev) {
                                    warn!("input injection error: {err}");
                                }
                            }
                        }
                    }
                    MessageType::Ping => {
                        let pong = Packet::new(MessageType::Pong, 0, pkt.timestamp_us, Vec::new());
                        if let Ok(mut w) = reader_writer.lock() {
                            use std::io::Write;
                            if pong.write_to(&mut *w).is_err() || w.flush().is_err() {
                                break;
                            }
                        }
                    }
                    MessageType::RequestKeyframe => {
                        reader_kf.store(true, Ordering::Release);
                    }
                    MessageType::Pong | MessageType::Hello | MessageType::StreamConfig | MessageType::VideoFrame => {}
                }
            }
            reader_alive.store(false, Ordering::Release);
        })?;

    // 5. Capture -> Encode -> Send loop with drift-compensated pacing
    let frame_interval = Duration::from_secs_f64(1.0 / (target_fps as f64));
    let mut next_tick = Instant::now();
    let mut nv12_buf = Vec::new();
    let mut sent_frames = 0u64;
    let mut sent_bytes = 0u64;
    let mut encode_ms_sum = 0.0f64;
    let mut stats_at = Instant::now();

    while session_alive.load(Ordering::Relaxed) && !global_shutdown.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now < next_tick {
            let sleep_for = next_tick - now;
            if sleep_for > Duration::from_millis(1) {
                thread::sleep(sleep_for);
            }
        }
        next_tick += frame_interval;
        if next_tick + frame_interval < Instant::now() {
            // Re-sync after stalls instead of bursting catch-up frames
            next_tick = Instant::now() + frame_interval;
        }

        let got_frame = match capturer.capture_nv12(16, &mut nv12_buf) {
            Ok(v) => v,
            Err(err) => {
                warn!("capture error: {err}");
                continue;
            }
        };
        if !got_frame {
            continue;
        }

        let force_idr = keyframe_requested.swap(false, Ordering::AcqRel);
        let ts_us = monotonic_us(session_start);
        let ts_100ns = (ts_us as i64).saturating_mul(10);

        let enc_start = Instant::now();
        let encoded = match encoder.encode_nv12(&nv12_buf, ts_100ns, force_idr) {
            Ok(v) => v,
            Err(err) => {
                warn!("encode error: {err}");
                continue;
            }
        };
        encode_ms_sum += enc_start.elapsed().as_secs_f64() * 1000.0;

        if let Some(frame) = encoded {
            let mut flags = 0u8;
            if frame.is_keyframe {
                flags |= VIDEO_FLAG_KEYFRAME;
            }
            if frame.has_sps_pps {
                flags |= VIDEO_FLAG_HAS_SPS_PPS;
            }
            let payload_len = frame.data.len() as u64;
            let pkt = Packet::new(MessageType::VideoFrame, flags, ts_us, frame.data);
            let write_ok = {
                use std::io::Write;
                let mut w = writer.lock().unwrap();
                pkt.write_to(&mut *w).and_then(|_| Ok(w.flush()?)).is_ok()
            };
            if !write_ok {
                info!("[{}] client disconnected", opts.transport_label);
                break;
            }
            sent_frames += 1;
            sent_bytes += payload_len;
        }

        let stats_elapsed = stats_at.elapsed().as_secs_f64();
        if stats_elapsed >= 3.0 {
            let fps = sent_frames as f64 / stats_elapsed;
            let mbps = (sent_bytes as f64 * 8.0) / (stats_elapsed * 1_000_000.0);
            let avg_enc = if sent_frames > 0 {
                encode_ms_sum / sent_frames as f64
            } else {
                0.0
            };
            info!(
                "[{}] {:.1} fps | {:.2} Mbps | avg encode {:.2} ms",
                opts.transport_label, fps, mbps, avg_enc
            );
            sent_frames = 0;
            sent_bytes = 0;
            encode_ms_sum = 0.0;
            stats_at = Instant::now();
        }
    }

    session_alive.store(false, Ordering::Release);
    let _ = reader_handle.join();
    Ok(())
}
