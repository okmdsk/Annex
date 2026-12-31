//! Runs a single AnnexWire v1 streaming session over USB-C (`usbmuxd`) or Wi-Fi TCP.

use crate::capture::{
    enumerate_monitors, set_monitor_resolution, CursorUpdate, DesktopCapturer, MonitorInfo,
};
use crate::encoder::{VideoCodec, VideoEncoder};
use crate::input::InputInjector;
use crate::protocol::{
    AuthResultPayload, HelloPayload, InputEventPayload, MessageType, Packet, StreamConfigPayload,
    AUTH_STATUS_FAILED, AUTH_STATUS_OK, HELLO_FLAG_SUPPORTS_CURSOR, HELLO_FLAG_SUPPORTS_HEVC,
    MAX_CONTROL_PAYLOAD_LEN, VIDEO_FLAG_HAS_SPS_PPS, VIDEO_FLAG_KEYFRAME,
};
use anyhow::{Context, Result};
use std::collections::VecDeque;
use std::io::Write;
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

const MAX_QUEUED_VIDEO_FRAMES: usize = 2;
const CLIENT_LIVENESS_TIMEOUT_US: u64 = 5_000_000; // 5 seconds
const WRITE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecPreference {
    Auto,
    H264,
    Hevc,
}

pub struct SessionOptions {
    pub monitor: MonitorInfo,
    pub fps: u8,
    pub bitrate_kbps: u32,
    pub enable_input: bool,
    pub auth_pin: Option<String>,
    pub codec_preference: CodecPreference,
    pub transport_label: &'static str,
}

#[cfg(windows)]
struct HighResTimerGuard;

#[cfg(windows)]
impl HighResTimerGuard {
    fn new() -> Self {
        #[link(name = "winmm")]
        extern "system" {
            fn timeBeginPeriod(u_period: u32) -> u32;
        }
        unsafe {
            timeBeginPeriod(1);
        }
        Self
    }
}

#[cfg(windows)]
impl Drop for HighResTimerGuard {
    fn drop(&mut self) {
        #[link(name = "winmm")]
        extern "system" {
            fn timeEndPeriod(u_period: u32) -> u32;
        }
        unsafe {
            timeEndPeriod(1);
        }
    }
}

#[cfg(not(windows))]
struct HighResTimerGuard;

#[cfg(not(windows))]
impl HighResTimerGuard {
    fn new() -> Self {
        Self
    }
}

struct TxQueueState {
    control: VecDeque<Vec<u8>>,
    pending_cursor_pos: Option<Vec<u8>>,
    video: VecDeque<Vec<u8>>,
    waiting_for_idr: bool,
    closed: bool,
}

struct TxQueue {
    state: Mutex<TxQueueState>,
    cv: Condvar,
}

impl TxQueue {
    fn new() -> Self {
        Self {
            state: Mutex::new(TxQueueState {
                control: VecDeque::new(),
                pending_cursor_pos: None,
                video: VecDeque::new(),
                waiting_for_idr: false,
                closed: false,
            }),
            cv: Condvar::new(),
        }
    }

    fn push_control(&self, bytes: Vec<u8>) -> bool {
        let mut guard = self.state.lock().unwrap();
        if guard.closed {
            return false;
        }
        guard.control.push_back(bytes);
        self.cv.notify_one();
        true
    }

    fn push_cursor_pos(&self, bytes: Vec<u8>) -> bool {
        let mut guard = self.state.lock().unwrap();
        if guard.closed {
            return false;
        }
        // Coalesce cursor position updates so only the freshest coordinate is sent.
        guard.pending_cursor_pos = Some(bytes);
        self.cv.notify_one();
        true
    }

    /// Enqueues an encoded video packet. Keeps the queue bounded to `MAX_QUEUED_VIDEO_FRAMES`
    /// without corrupting reference chains: dropping a non-keyframe triggers an IDR request.
    fn push_video(&self, bytes: Vec<u8>, is_keyframe: bool, keyframe_req: &AtomicBool) -> bool {
        let mut guard = self.state.lock().unwrap();
        if guard.closed {
            return false;
        }
        if is_keyframe {
            guard.video.clear();
            guard.waiting_for_idr = false;
            guard.video.push_back(bytes);
            self.cv.notify_one();
            return true;
        }
        if guard.waiting_for_idr {
            return true;
        }
        if guard.video.len() >= MAX_QUEUED_VIDEO_FRAMES {
            guard.waiting_for_idr = true;
            keyframe_req.store(true, Ordering::Release);
            return true;
        }
        guard.video.push_back(bytes);
        self.cv.notify_one();
        true
    }

    fn pop_next(&self) -> Option<Vec<u8>> {
        let mut guard = self.state.lock().unwrap();
        loop {
            if let Some(pkt) = guard.control.pop_front() {
                return Some(pkt);
            }
            if let Some(pos) = guard.pending_cursor_pos.take() {
                return Some(pos);
            }
            if let Some(vid) = guard.video.pop_front() {
                return Some(vid);
            }
            if guard.closed {
                return None;
            }
            guard = self.cv.wait(guard).unwrap();
        }
    }

    fn close(&self) {
        let mut guard = self.state.lock().unwrap();
        guard.closed = true;
        guard.control.clear();
        guard.pending_cursor_pos = None;
        guard.video.clear();
        self.cv.notify_all();
    }
}

fn monotonic_us(start: Instant) -> u64 {
    start.elapsed().as_micros() as u64
}

fn choose_initial_codec(pref: CodecPreference, client_supports_hevc: bool) -> VideoCodec {
    match pref {
        CodecPreference::H264 => VideoCodec::H264,
        CodecPreference::Auto | CodecPreference::Hevc => {
            if client_supports_hevc {
                VideoCodec::Hevc
            } else {
                VideoCodec::H264
            }
        }
    }
}

fn create_encoder_with_fallback(
    preferred: VideoCodec,
    width: u32,
    height: u32,
    fps: u32,
    bitrate_kbps: u32,
    capturer: &DesktopCapturer,
    allow_gpu: bool,
) -> Result<VideoEncoder> {
    #[cfg(windows)]
    {
        let dev = if allow_gpu {
            Some(capturer.d3d11_device())
        } else {
            None
        };
        if preferred == VideoCodec::Hevc {
            match VideoEncoder::new_with_d3d11(VideoCodec::Hevc, width, height, fps, bitrate_kbps, dev)
            {
                Ok(enc) => return Ok(enc),
                Err(err) => {
                    warn!("HEVC encoder unavailable ({err:#}); falling back to H.264");
                }
            }
        }
        VideoEncoder::new_with_d3d11(VideoCodec::H264, width, height, fps, bitrate_kbps, dev)
    }
    #[cfg(not(windows))]
    {
        let _ = (capturer, allow_gpu);
        if preferred == VideoCodec::Hevc {
            match VideoEncoder::new(VideoCodec::Hevc, width, height, fps, bitrate_kbps) {
                Ok(enc) => return Ok(enc),
                Err(err) => {
                    warn!("HEVC encoder unavailable ({err:#}); falling back to H.264");
                }
            }
        }
        VideoEncoder::new(VideoCodec::H264, width, height, fps, bitrate_kbps)
    }
}

fn encode_stream_config_bytes(
    w_px: u32,
    h_px: u32,
    fps: u8,
    codec: VideoCodec,
    bitrate_kbps: u32,
    mon: &MonitorInfo,
    ts_us: u64,
) -> Result<Vec<u8>> {
    let cfg = StreamConfigPayload {
        width: w_px as u16,
        height: h_px as u16,
        fps,
        codec: codec.wire_id(),
        bitrate_kbps,
        monitor_index: mon.index as u8,
        monitor_name: mon.name.clone(),
    };
    Packet::new(MessageType::StreamConfig, 0, ts_us, cfg.encode()?).encode()
}

fn send_cursor_update(tx_queue: &TxQueue, update: CursorUpdate, ts_us: u64) -> bool {
    if let Some(shape) = update.shape {
        match shape.encode() {
            Ok(payload) => {
                if let Ok(bytes) = Packet::new(MessageType::CursorShape, 0, ts_us, payload).encode()
                {
                    if !tx_queue.push_control(bytes) {
                        return false;
                    }
                }
            }
            Err(err) => {
                debug!("skipping invalid cursor shape: {err}");
            }
        }
    }
    if let Some(pos) = update.pos {
        if let Ok(bytes) =
            Packet::new(MessageType::CursorPos, 0, ts_us, pos.encode().to_vec()).encode()
        {
            if !tx_queue.push_cursor_pos(bytes) {
                return false;
            }
        }
    }
    true
}

pub fn run_session(
    mut stream: TcpStream,
    opts: SessionOptions,
    global_shutdown: Arc<AtomicBool>,
) -> Result<()> {
    let _timer_guard = HighResTimerGuard::new();

    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;

    let mut read_stream = stream.try_clone().context("cloning TCP stream for reader")?;
    let shutdown_stream = stream
        .try_clone()
        .context("cloning TCP stream for shutdown")?;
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
    let client_supports_hevc = (hello_pkt.flags & HELLO_FLAG_SUPPORTS_HEVC) != 0;
    let client_supports_cursor = (hello_pkt.flags & HELLO_FLAG_SUPPORTS_CURSOR) != 0;
    info!(
        "[{}] client connected: {} (requested {}x{} @ {}fps, hevc={}, remote_cursor={})",
        opts.transport_label,
        hello.device_name,
        hello.width,
        hello.height,
        hello.fps,
        client_supports_hevc,
        client_supports_cursor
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
        challenge.write_to(&mut stream)?;
        stream.flush()?;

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
                let _ = fail_pkt.write_to(&mut stream).and_then(|_| Ok(stream.flush()?));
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
        ok_pkt.write_to(&mut stream)?;
        stream.flush()?;
        info!("[{}] client PIN authentication succeeded", opts.transport_label);
    }

    // 2. Refresh current monitor state, apply iPad's requested resolution to virtual
    //    (non-primary) display if available, then initialize DXGI capture & video encoder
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
        client_supports_cursor,
    )?;
    let (mut enc_w, mut enc_h) = capturer.output_size();
    let initial_codec = choose_initial_codec(opts.codec_preference, client_supports_hevc);
    let mut encoder = create_encoder_with_fallback(
        initial_codec,
        enc_w,
        enc_h,
        target_fps as u32,
        opts.bitrate_kbps,
        &capturer,
        true,
    )?;
    #[cfg(windows)]
    let mut use_gpu_pipeline = encoder.is_gpu_input();
    #[cfg(not(windows))]
    let use_gpu_pipeline = false;

    // 3. Spawn dedicated priority TX writer thread so capture/encode never contends with Pong or TCP writes
    let session_alive = Arc::new(AtomicBool::new(true));
    let keyframe_requested = Arc::new(AtomicBool::new(true)); // Force IDR on first frame
    let last_client_rx_us = Arc::new(AtomicU64::new(monotonic_us(session_start)));
    let tx_queue = Arc::new(TxQueue::new());

    let tx_alive = Arc::clone(&session_alive);
    let tx_q = Arc::clone(&tx_queue);
    let tx_shutdown_stream = shutdown_stream
        .try_clone()
        .context("cloning TCP stream for TX shutdown")?;
    let tx_handle = thread::Builder::new()
        .name("annex-tx".to_string())
        .spawn(move || {
            while let Some(buf) = tx_q.pop_next() {
                if stream.write_all(&buf).is_err() {
                    break;
                }
            }
            tx_alive.store(false, Ordering::Release);
            tx_q.close();
            let _ = tx_shutdown_stream.shutdown(Shutdown::Both);
        })?;

    // Send initial StreamConfig through TX thread
    let initial_cfg = encode_stream_config_bytes(
        enc_w,
        enc_h,
        target_fps,
        encoder.codec(),
        opts.bitrate_kbps,
        capturer.monitor(),
        monotonic_us(session_start),
    )?;
    if !tx_queue.push_control(initial_cfg) {
        tx_queue.close();
        let _ = tx_handle.join();
        return Ok(());
    }

    // 4. Spawn input & control reader thread with liveness watchdog
    let reader_alive = Arc::clone(&session_alive);
    let reader_shutdown = Arc::clone(&global_shutdown);
    let reader_kf = Arc::clone(&keyframe_requested);
    let reader_tx = Arc::clone(&tx_queue);
    let reader_last_rx = Arc::clone(&last_client_rx_us);
    let reader_shutdown_stream = shutdown_stream
        .try_clone()
        .context("cloning TCP stream for RX shutdown")?;
    let injector = Arc::new(Mutex::new(InputInjector::new(capturer.monitor().rect())));
    let reader_injector = Arc::clone(&injector);
    let enable_input = opts.enable_input;
    let reader_transport = opts.transport_label;

    read_stream.set_read_timeout(Some(Duration::from_millis(250)))?;
    let reader_handle = thread::Builder::new()
        .name("annex-ctrl-rx".to_string())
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
                            let now_us = monotonic_us(session_start);
                            let last_us = reader_last_rx.load(Ordering::Acquire);
                            if now_us.saturating_sub(last_us) > CLIENT_LIVENESS_TIMEOUT_US {
                                warn!(
                                    "[{}] client liveness timeout ({:.1}s without packet); closing session",
                                    reader_transport,
                                    (now_us.saturating_sub(last_us)) as f64 / 1_000_000.0
                                );
                                break;
                            }
                            continue;
                        }
                        debug!("control reader closed: {err}");
                        break;
                    }
                };

                reader_last_rx.store(monotonic_us(session_start), Ordering::Release);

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
                        if let Ok(pong_bytes) =
                            Packet::new(MessageType::Pong, 0, pkt.timestamp_us, Vec::new()).encode()
                        {
                            if !reader_tx.push_control(pong_bytes) {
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
                    | MessageType::AuthResult
                    | MessageType::CursorShape
                    | MessageType::CursorPos => {}
                }
            }
            reader_alive.store(false, Ordering::Release);
            reader_tx.close();
            let _ = reader_shutdown_stream.shutdown(Shutdown::Both);
        })?;

    // 5. Event-driven Capture -> Encode -> Non-blocking TX Queue loop
    //    - Mouse-only DXGI wakes emit CursorShape/CursorPos immediately with 0 GPU copy & 0 encode
    //    - 1ms Windows timer precision ensures smooth 60fps pacing without 15.6ms oversleep
    let frame_interval = Duration::from_secs_f64(1.0 / (target_fps as f64));
    let mut last_video_sent = Instant::now() - frame_interval;
    let mut nv12_buf = Vec::new();
    let mut sent_frames = 0u64;
    let mut sent_bytes = 0u64;
    let mut encode_ms_sum = 0.0f64;
    let mut stats_at = Instant::now();

    while session_alive.load(Ordering::Relaxed) && !global_shutdown.load(Ordering::Relaxed) {
        let now_us = monotonic_us(session_start);
        let last_rx_us = last_client_rx_us.load(Ordering::Acquire);
        if now_us.saturating_sub(last_rx_us) > CLIENT_LIVENESS_TIMEOUT_US {
            warn!(
                "[{}] client liveness timeout in capture loop; closing session",
                opts.transport_label
            );
            break;
        }

        let force_send = keyframe_requested.load(Ordering::Acquire);
        let since_last = last_video_sent.elapsed();
        let allow_encode = since_last >= frame_interval.saturating_sub(Duration::from_micros(500));
        let pending_video = capturer.has_pending_video();
        let timeout_ms: u32 = if force_send || (pending_video && allow_encode) {
            0
        } else if pending_video {
            frame_interval
                .saturating_sub(since_last)
                .as_millis()
                .clamp(1, 4) as u32
        } else {
            8
        };

        #[cfg(windows)]
        let (gpu_tex, cursor_upd) = if use_gpu_pipeline {
            match capturer.capture_gpu_nv12(timeout_ms, allow_encode, force_send) {
                Ok(pair) => pair,
                Err(err) => {
                    warn!("GPU zero-copy capture failed ({err:#}); falling back to CPU NV12");
                    use_gpu_pipeline = false;
                    encoder = create_encoder_with_fallback(
                        encoder.codec(),
                        enc_w,
                        enc_h,
                        target_fps as u32,
                        opts.bitrate_kbps,
                        &capturer,
                        false,
                    )?;
                    continue;
                }
            }
        } else {
            (None, CursorUpdate::default())
        };

        #[cfg(windows)]
        let (got_frame, cursor_upd) = if use_gpu_pipeline {
            (gpu_tex.is_some(), cursor_upd)
        } else {
            match capturer.capture_nv12(timeout_ms, allow_encode, force_send, &mut nv12_buf) {
                Ok(pair) => pair,
                Err(err) => {
                    warn!("capture error: {err}");
                    continue;
                }
            }
        };

        #[cfg(not(windows))]
        let (got_frame, cursor_upd) =
            match capturer.capture_nv12(timeout_ms, allow_encode, force_send, &mut nv12_buf) {
                Ok(pair) => pair,
                Err(err) => {
                    warn!("capture error: {err}");
                    continue;
                }
            };

        if !send_cursor_update(&tx_queue, cursor_upd, monotonic_us(session_start)) {
            info!("[{}] client disconnected", opts.transport_label);
            break;
        }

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
            let preferred_codec = encoder.codec();
            match create_encoder_with_fallback(
                preferred_codec,
                cur_w,
                cur_h,
                target_fps as u32,
                opts.bitrate_kbps,
                &capturer,
                use_gpu_pipeline,
            ) {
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
                    match encode_stream_config_bytes(
                        enc_w,
                        enc_h,
                        target_fps,
                        encoder.codec(),
                        opts.bitrate_kbps,
                        capturer.monitor(),
                        monotonic_us(session_start),
                    ) {
                        Ok(cfg_bytes) => {
                            if !tx_queue.push_control(cfg_bytes) {
                                break;
                            }
                        }
                        Err(err) => {
                            warn!("failed to encode updated StreamConfig: {err}");
                            break;
                        }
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
                    if encoder.codec() == VideoCodec::Hevc {
                        warn!("GPU HEVC encode error ({err:#}); falling back to H.264");
                        match create_encoder_with_fallback(
                            VideoCodec::H264,
                            enc_w,
                            enc_h,
                            target_fps as u32,
                            opts.bitrate_kbps,
                            &capturer,
                            true,
                        ) {
                            Ok(new_enc) => {
                                use_gpu_pipeline = new_enc.is_gpu_input();
                                encoder = new_enc;
                                if let Ok(cfg_bytes) = encode_stream_config_bytes(
                                    enc_w,
                                    enc_h,
                                    target_fps,
                                    encoder.codec(),
                                    opts.bitrate_kbps,
                                    capturer.monitor(),
                                    monotonic_us(session_start),
                                ) {
                                    if !tx_queue.push_control(cfg_bytes) {
                                        break;
                                    }
                                }
                                keyframe_requested.store(true, Ordering::Release);
                                continue;
                            }
                            Err(fb_err) => {
                                warn!("H.264 GPU fallback failed ({fb_err:#}); trying CPU NV12");
                            }
                        }
                    } else {
                        warn!("GPU encode error ({err:#}); falling back to CPU NV12");
                    }
                    use_gpu_pipeline = false;
                    encoder = create_encoder_with_fallback(
                        VideoCodec::H264,
                        enc_w,
                        enc_h,
                        target_fps as u32,
                        opts.bitrate_kbps,
                        &capturer,
                        false,
                    )?;
                    if let Ok(cfg_bytes) = encode_stream_config_bytes(
                        enc_w,
                        enc_h,
                        target_fps,
                        encoder.codec(),
                        opts.bitrate_kbps,
                        capturer.monitor(),
                        monotonic_us(session_start),
                    ) {
                        if !tx_queue.push_control(cfg_bytes) {
                            break;
                        }
                    }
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
            let is_keyframe = frame.is_keyframe;
            let payload_len = frame.data.len() as u64;
            let pkt_bytes = Packet::new(MessageType::VideoFrame, flags, ts_us, frame.data).encode()?;
            if !tx_queue.push_video(pkt_bytes, is_keyframe, &keyframe_requested) {
                info!("[{}] client disconnected", opts.transport_label);
                break;
            }
            last_video_sent = Instant::now();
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
                "[{} {}] {:.1} fps | {:.2} Mbps | avg encode {:.2} ms",
                opts.transport_label,
                encoder.codec().label(),
                fps,
                mbps,
                avg_enc
            );
            sent_frames = 0;
            sent_bytes = 0;
            encode_ms_sum = 0.0;
            stats_at = Instant::now();
        }
    }

    session_alive.store(false, Ordering::Release);
    tx_queue.close();
    let _ = shutdown_stream.shutdown(Shutdown::Both);
    let _ = reader_handle.join();
    let _ = tx_handle.join();
    Ok(())
}
