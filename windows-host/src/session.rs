//! Runs a single MillerWire v1 streaming session over USB-C (`usbmuxd`) or Wi-Fi TCP.

use crate::capture::{enumerate_monitors, set_monitor_resolution, DesktopCapturer, MonitorInfo};
use crate::encoder::H264Encoder;
use crate::input::InputInjector;
use crate::protocol::{
    AuthResultPayload, HelloPayload, InputEventPayload, MessageType, Packet, StreamConfigPayload,
    AUTH_STATUS_FAILED, AUTH_STATUS_OK, CODEC_H264_ANNEXB, MAX_CONTROL_PAYLOAD_LEN,
    VIDEO_FLAG_HAS_SPS_PPS, VIDEO_FLAG_KEYFRAME,
};
use anyhow::{Context, Result};
use std::io::Write;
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
    pub auth_pin: Option<String>,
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
    let writer = Arc::new(Mutex::new(stream));
    let session_start = Instant::now();

    // 1. Receive Hello from iPad client
    let hello_pkt =
        Packet::decode_from_reader_with_limit(&mut read_stream, MAX_CONTROL_PAYLOAD_LEN)
            .context("waiting for Hello")?;
    let hello = if hello_pkt.msg_type == MessageType::Hello {
        HelloPayload::decode(&hello_pkt.payload)?
    } else {
        anyhow::bail!("expected Hello (0x01), got {:?}", hello_pkt.msg_type);
    };
    info!(
        "[{}] client connected: {} (requested {}x{} @ {}fps)",
        opts.transport_label, hello.device_name, hello.width, hello.height, hello.fps
    );

    // 1b. Require HMAC-SHA256 challenge-response PIN authentication before changing
    //     display settings, capturing video, or accepting input events.
    if let Some(ref pin) = opts.auth_pin {
        let nonce = crate::auth::generate_nonce().context("generating auth nonce")?;
        let challenge = Packet::new(
            MessageType::AuthChallenge,
            0,
            monotonic_us(session_start),
            nonce.to_vec(),
        );
        {
            use std::io::Write;
            let mut w = writer.lock().unwrap();
            challenge.write_to(&mut *w)?;
            w.flush()?;
        }

        let resp_pkt =
            Packet::decode_from_reader_with_limit(&mut read_stream, MAX_CONTROL_PAYLOAD_LEN)
                .context("waiting for AuthResponse")?;
        let ok = resp_pkt.msg_type == MessageType::AuthResponse
            && crate::auth::verify_auth_response(pin, &nonce, &resp_pkt.payload);

        if !ok {
            warn!(
                "[{}] authentication failed from {:?}",
                opts.transport_label,
                read_stream.peer_addr().ok()
            );
            thread::sleep(Duration::from_secs(1));
            let fail = AuthResultPayload {
                status: AUTH_STATUS_FAILED,
                message: "Invalid PIN".to_string(),
            };
            if let Ok(payload) = fail.encode() {
                let fail_pkt = Packet::new(
                    MessageType::AuthResult,
                    0,
                    monotonic_us(session_start),
                    payload,
                );
                use std::io::Write;
                let mut w = writer.lock().unwrap();
                let _ = fail_pkt.write_to(&mut *w).and_then(|_| Ok(w.flush()?));
            }
            anyhow::bail!("client PIN authentication failed");
        }

        let ok_payload = AuthResultPayload {
            status: AUTH_STATUS_OK,
            message: "OK".to_string(),
        }
        .encode()?;
        let ok_pkt = Packet::new(
            MessageType::AuthResult,
            0,
            monotonic_us(session_start),
            ok_payload,
        );
        {
            use std::io::Write;
            let mut w = writer.lock().unwrap();
            ok_pkt.write_to(&mut *w)?;
            w.flush()?;
        }
        info!("[{}] client PIN authentication succeeded", opts.transport_label);
    }

    // 2. Refresh current monitor state, apply iPad's requested resolution to virtual
    //    (non-primary) display if available, then initialize DXGI capture & H.264 encoder
    let target_fps = if opts.fps > 0 { opts.fps } else { hello.fps.max(30) };
    let mut active_monitor = enumerate_monitors()
        .ok()
        .and_then(|mons| {
            mons.into_iter()
                .find(|m| m.name == opts.monitor.name || m.index == opts.monitor.index)
        })
        .unwrap_or_else(|| opts.monitor.clone());

    if !active_monitor.is_primary
        && hello.width > 0
        && hello.height > 0
        && (hello.width as u32 != active_monitor.width
            || hello.height as u32 != active_monitor.height)
    {
        if set_monitor_resolution(
            &active_monitor.name,
            hello.width as u32,
            hello.height as u32,
            target_fps as u32,
        ) {
            thread::sleep(Duration::from_millis(150));
            if let Ok(monitors) = enumerate_monitors() {
                if let Some(updated) = monitors
                    .into_iter()
                    .find(|m| m.name == active_monitor.name)
                {
                    active_monitor = updated;
                }
            }
        }
    }

    let mut capturer = DesktopCapturer::new(
        active_monitor.clone(),
        active_monitor.width,
        active_monitor.height,
    )?;
    let (mut enc_w, mut enc_h) = capturer.output_size();
    #[cfg(windows)]
    let mut encoder = H264Encoder::new_with_d3d11(
        enc_w,
        enc_h,
        target_fps as u32,
        opts.bitrate_kbps,
        Some(capturer.d3d11_device()),
    )?;
    #[cfg(not(windows))]
    let mut encoder = H264Encoder::new(enc_w, enc_h, target_fps as u32, opts.bitrate_kbps)?;
    #[cfg(windows)]
    let mut use_gpu_pipeline = encoder.is_gpu_input();

    // 3. Send StreamConfig back to client
    let send_stream_config = |w_px: u32, h_px: u32, mon: &MonitorInfo| -> Result<()> {
        let cfg = StreamConfigPayload {
            width: w_px as u16,
            height: h_px as u16,
            fps: target_fps,
            codec: CODEC_H264_ANNEXB,
            bitrate_kbps: opts.bitrate_kbps,
            monitor_index: mon.index as u8,
            monitor_name: mon.name.clone(),
        };
        let cfg_pkt = Packet::new(
            MessageType::StreamConfig,
            0,
            monotonic_us(session_start),
            cfg.encode()?,
        );
        use std::io::Write;
        let mut w = writer.lock().unwrap();
        cfg_pkt.write_to(&mut *w)?;
        w.flush()?;
        Ok(())
    };
    send_stream_config(enc_w, enc_h, capturer.monitor())?;

    // 4. Spawn input & control reader thread
    let session_alive = Arc::new(AtomicBool::new(true));
    let keyframe_requested = Arc::new(AtomicBool::new(true)); // Force IDR on first frame

    let reader_alive = Arc::clone(&session_alive);
    let reader_shutdown = Arc::clone(&global_shutdown);
    let reader_kf = Arc::clone(&keyframe_requested);
    let reader_writer = Arc::clone(&writer);
    let injector = Arc::new(Mutex::new(InputInjector::new(capturer.monitor().rect())));
    let reader_injector = Arc::clone(&injector);
    let enable_input = opts.enable_input;

    read_stream.set_read_timeout(Some(Duration::from_millis(250)))?;
    let reader_handle = thread::Builder::new()
        .name("miller-ctrl-rx".to_string())
        .spawn(move || {
            while reader_alive.load(Ordering::Relaxed)
                && !reader_shutdown.load(Ordering::Relaxed)
            {
                let pkt = match Packet::decode_from_reader_with_limit(
                    &mut read_stream,
                    MAX_CONTROL_PAYLOAD_LEN,
                ) {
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
                                if let Ok(inj) = reader_injector.lock() {
                                    if let Err(err) = inj.inject(ev) {
                                        warn!("input injection error: {err}");
                                    }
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
                    MessageType::Pong
                    | MessageType::Hello
                    | MessageType::StreamConfig
                    | MessageType::VideoFrame
                    | MessageType::AuthChallenge
                    | MessageType::AuthResponse
                    | MessageType::AuthResult => {}
                }
            }
            reader_alive.store(false, Ordering::Release);
        })?;

    // 5. Low-latency Capture -> Encode -> Direct TCP Send loop
    //    - Pace BEFORE capture (never sleep on an already-captured frame)
    //    - Use GPU zero-copy D3D11 VideoProcessor -> IMFDXGIDeviceManager when available
    let frame_interval = Duration::from_secs_f64(1.0 / (target_fps as f64));
    let mut last_frame_sent = Instant::now() - frame_interval;
    let mut nv12_buf = Vec::new();
    let mut tx_buf = Vec::with_capacity(256 * 1024);
    let mut sent_frames = 0u64;
    let mut sent_bytes = 0u64;
    let mut encode_ms_sum = 0.0f64;
    let mut stats_at = Instant::now();

    while session_alive.load(Ordering::Relaxed) && !global_shutdown.load(Ordering::Relaxed) {
        // Pace BEFORE acquiring the next frame so captured frames are encoded & sent with 0ms wait
        let since_last = last_frame_sent.elapsed();
        if since_last < frame_interval {
            let rem = frame_interval - since_last;
            if rem > Duration::from_millis(1) {
                thread::sleep(rem - Duration::from_millis(1));
            }
        }

        let force_send = keyframe_requested.load(Ordering::Acquire);

        #[cfg(windows)]
        let gpu_tex = if use_gpu_pipeline {
            match capturer.capture_gpu_nv12(2, force_send) {
                Ok(tex_opt) => tex_opt,
                Err(err) => {
                    warn!("GPU zero-copy capture failed ({err:#}); falling back to CPU NV12");
                    use_gpu_pipeline = false;
                    encoder = H264Encoder::new(enc_w, enc_h, target_fps as u32, opts.bitrate_kbps)?;
                    continue;
                }
            }
        } else {
            None
        };

        #[cfg(windows)]
        let got_frame = if use_gpu_pipeline {
            gpu_tex.is_some()
        } else {
            match capturer.capture_nv12(2, force_send, &mut nv12_buf) {
                Ok(v) => v,
                Err(err) => {
                    warn!("capture error: {err}");
                    continue;
                }
            }
        };

        #[cfg(not(windows))]
        let got_frame = match capturer.capture_nv12(2, force_send, &mut nv12_buf) {
            Ok(v) => v,
            Err(err) => {
                warn!("capture error: {err}");
                continue;
            }
        };

        if !got_frame {
            continue;
        }

        // If Windows Display Settings changed the monitor resolution, reinitialize encoder & notify iPad
        let (cur_w, cur_h) = capturer.output_size();
        if cur_w != enc_w || cur_h != enc_h {
            info!(
                "[{}] display resolution changed: {}x{} -> {}x{}, reinitializing encoder",
                opts.transport_label, enc_w, enc_h, cur_w, cur_h
            );
            #[cfg(windows)]
            let new_enc_res = H264Encoder::new_with_d3d11(
                cur_w,
                cur_h,
                target_fps as u32,
                opts.bitrate_kbps,
                if use_gpu_pipeline {
                    Some(capturer.d3d11_device())
                } else {
                    None
                },
            );
            #[cfg(not(windows))]
            let new_enc_res = H264Encoder::new(cur_w, cur_h, target_fps as u32, opts.bitrate_kbps);

            match new_enc_res {
                Ok(new_enc) => {
                    #[cfg(windows)]
                    {
                        use_gpu_pipeline = new_enc.is_gpu_input();
                    }
                    encoder = new_enc;
                    enc_w = cur_w;
                    enc_h = cur_h;
                    if let Ok(mut inj) = injector.lock() {
                        inj.update_rect(capturer.monitor().rect());
                    }
                    if let Err(err) = send_stream_config(enc_w, enc_h, capturer.monitor()) {
                        warn!("failed to send updated StreamConfig: {err}");
                        break;
                    }
                    keyframe_requested.store(true, Ordering::Release);
                }
                Err(err) => {
                    warn!("failed to reinitialize encoder for {}x{}: {err}", cur_w, cur_h);
                    continue;
                }
            }
        }

        let force_idr = keyframe_requested.swap(false, Ordering::AcqRel);
        let ts_us = monotonic_us(session_start);
        let ts_100ns = (ts_us as i64).saturating_mul(10);

        let enc_start = Instant::now();
        #[cfg(windows)]
        let encoded = if let Some(ref tex) = gpu_tex {
            match encoder.encode_d3d11_texture(tex, ts_100ns, force_idr) {
                Ok(v) => v,
                Err(err) => {
                    warn!("GPU encode error ({err:#}); falling back to CPU NV12");
                    use_gpu_pipeline = false;
                    encoder = H264Encoder::new(enc_w, enc_h, target_fps as u32, opts.bitrate_kbps)?;
                    keyframe_requested.store(true, Ordering::Release);
                    continue;
                }
            }
        } else {
            match encoder.encode_nv12(&nv12_buf, ts_100ns, force_idr) {
                Ok(v) => v,
                Err(err) => {
                    warn!("encode error: {err}");
                    continue;
                }
            }
        };
        #[cfg(not(windows))]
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
            tx_buf.clear();
            let write_ok = pkt.write_to(&mut tx_buf).is_ok() && {
                let mut w = writer.lock().unwrap();
                w.write_all(&tx_buf).is_ok()
            };
            if !write_ok {
                info!("[{}] client disconnected", opts.transport_label);
                break;
            }
            last_frame_sent = Instant::now();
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
            debug!(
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
