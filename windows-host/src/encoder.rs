//! Low-latency H.264 / HEVC (H.265) Annex-B encoder using Windows Media Foundation MFT.
//! Prefers GPU hardware encoders (NVENC / QuickSync / AMF) with automatic fallback to software H.264.

use crate::protocol::{CODEC_H264_ANNEXB, CODEC_HEVC_ANNEXB};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    Hevc,
}

impl VideoCodec {
    pub fn wire_id(self) -> u8 {
        match self {
            Self::H264 => CODEC_H264_ANNEXB,
            Self::Hevc => CODEC_HEVC_ANNEXB,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Hevc => "HEVC",
        }
    }
}

#[derive(Debug, Clone)]
pub struct EncodedFrame {
    pub data: Vec<u8>,
    pub is_keyframe: bool,
    pub has_sps_pps: bool,
}

/// Scans an H.264 Annex-B byte buffer for IDR (5), SPS (7), and PPS (8) NAL units.
pub fn scan_annexb_flags(data: &[u8]) -> (bool, bool) {
    let mut is_keyframe = false;
    let mut has_sps = false;
    let mut has_pps = false;
    let mut i = 0;
    let len = data.len();

    while i + 3 < len {
        let sc_len = if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            3
        } else if i + 4 < len
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            4
        } else {
            i += 1;
            continue;
        };

        let nal_pos = i + sc_len;
        if nal_pos < len {
            let nal_type = data[nal_pos] & 0x1F;
            match nal_type {
                5 => is_keyframe = true,
                7 => has_sps = true,
                8 => has_pps = true,
                _ => {}
            }
        }
        i = nal_pos + 1;
    }

    (is_keyframe, has_sps && has_pps)
}

/// Scans an HEVC (H.265) Annex-B byte buffer for IRAP (16..=21), VPS (32), SPS (33), and PPS (34) NAL units.
pub fn scan_hevc_annexb_flags(data: &[u8]) -> (bool, bool) {
    let mut is_keyframe = false;
    let mut has_vps = false;
    let mut has_sps = false;
    let mut has_pps = false;
    let mut i = 0;
    let len = data.len();

    while i + 3 < len {
        let sc_len = if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            3
        } else if i + 4 < len
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            4
        } else {
            i += 1;
            continue;
        };

        let nal_pos = i + sc_len;
        if nal_pos < len {
            let nal_type = (data[nal_pos] >> 1) & 0x3F;
            match nal_type {
                16..=21 => is_keyframe = true,
                32 => has_vps = true,
                33 => has_sps = true,
                34 => has_pps = true,
                _ => {}
            }
        }
        i = nal_pos + 1;
    }

    (is_keyframe, has_vps && has_sps && has_pps)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn scan_video_flags(codec: VideoCodec, data: &[u8]) -> (bool, bool) {
    match codec {
        VideoCodec::H264 => scan_annexb_flags(data),
        VideoCodec::Hevc => scan_hevc_annexb_flags(data),
    }
}

#[cfg(windows)]
mod platform {
    use super::{scan_video_flags, EncodedFrame, VideoCodec};
    use anyhow::{bail, Context, Result};
    use std::mem::ManuallyDrop;
    use tracing::{debug, info, warn};
    use windows::core::{Interface, IUnknown, VARIANT};
    use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
    use windows::Win32::Media::MediaFoundation::{
        eAVEncCommonRateControlMode_CBR, eAVEncH264VProfile_High, eAVEncH265VProfile_Main_420_8,
        CLSID_MSH264EncoderMFT, CODECAPI_AVEncCommonBufferSize, CODECAPI_AVEncCommonMeanBitRate,
        CODECAPI_AVEncCommonQualityVsSpeed, CODECAPI_AVEncCommonRateControlMode,
        CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize,
        CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVLowLatencyMode, ICodecAPI, IMF2DBuffer,
        IMFActivate, IMFDXGIDeviceManager, IMFMediaEventGenerator, IMFMediaType, IMFSample,
        IMFTransform, MFCreateDXGIDeviceManager, MFCreateDXGISurfaceBuffer, MFCreateMediaType,
        MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFShutdown, MFStartup, MFTEnumEx,
        MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_NV12, MFVideoInterlace_Progressive,
        METransformHaveOutput, METransformNeedInput, MFT_CATEGORY_VIDEO_ENCODER,
        MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER, MFT_MESSAGE_COMMAND_FLUSH,
        MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_END_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER,
        MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO, MF_EVENT_FLAG_NONE,
        MF_EVENT_FLAG_NO_WAIT, MF_LOW_LATENCY, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
        MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE,
        MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_SA_D3D11_AWARE, MF_TRANSFORM_ASYNC,
        MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION, MFSTARTUP_FULL,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER,
    };

    fn pack_u64(hi: u32, lo: u32) -> u64 {
        ((hi as u64) << 32) | (lo as u64)
    }

    pub struct VideoEncoder {
        codec: VideoCodec,
        mft: IMFTransform,
        codec_api: Option<ICodecAPI>,
        event_gen: Option<IMFMediaEventGenerator>,
        _dxgi_manager: Option<IMFDXGIDeviceManager>,
        gpu_input_enabled: bool,
        is_async: bool,
        pending_inputs: u32,
        mft_provides_samples: bool,
        output_buffer_size: u32,
        output_stream_id: u32,
        input_stream_id: u32,
        width: u32,
        height: u32,
        fps: u32,
    }

    impl VideoEncoder {
        pub fn new(
            codec: VideoCodec,
            width: u32,
            height: u32,
            fps: u32,
            bitrate_kbps: u32,
        ) -> Result<Self> {
            Self::new_with_d3d11(codec, width, height, fps, bitrate_kbps, None)
        }

        pub fn new_with_d3d11(
            codec: VideoCodec,
            width: u32,
            height: u32,
            fps: u32,
            bitrate_kbps: u32,
            d3d_device: Option<&ID3D11Device>,
        ) -> Result<Self> {
            unsafe {
                MFStartup(MF_VERSION, MFSTARTUP_FULL).context("MFStartup failed")?;

                let (mft, label) = Self::create_encoder_mft(codec)?;
                info!("selected {} encoder: {label}", codec.label());

                // Check whether MFT is asynchronous (common on NVENC / QuickSync / AMF)
                // and enable MF_LOW_LATENCY to eliminate internal multi-frame lookahead buffering.
                let mut is_async = false;
                let mut d3d11_aware = false;
                if let Ok(attrs) = mft.GetAttributes() {
                    let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
                    if let Ok(aware) = attrs.GetUINT32(&MF_SA_D3D11_AWARE) {
                        d3d11_aware = aware != 0;
                    }
                    if let Ok(async_flag) = attrs.GetUINT32(&MF_TRANSFORM_ASYNC) {
                        if async_flag != 0 {
                            is_async = true;
                            attrs
                                .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                                .context("failed to unlock async hardware MFT")?;
                            debug!("unlocked async hardware MFT");
                        }
                    }
                }

                // Attach D3D11 device manager for zero-copy GPU NV12 input when supported
                let mut dxgi_manager: Option<IMFDXGIDeviceManager> = None;
                let mut gpu_input_enabled = false;
                if d3d11_aware {
                    if let Some(dev) = d3d_device {
                        let mut reset_token = 0u32;
                        let mut mgr: Option<IMFDXGIDeviceManager> = None;
                        if MFCreateDXGIDeviceManager(&mut reset_token, &mut mgr).is_ok() {
                            if let Some(mgr) = mgr {
                                if mgr.ResetDevice(dev, reset_token).is_ok()
                                    && mft
                                        .ProcessMessage(
                                            MFT_MESSAGE_SET_D3D_MANAGER,
                                            mgr.as_raw() as usize,
                                        )
                                        .is_ok()
                                {
                                    gpu_input_enabled = true;
                                    dxgi_manager = Some(mgr);
                                    info!(
                                        "{} encoder GPU zero-copy enabled (IMFDXGIDeviceManager)",
                                        codec.label()
                                    );
                                } else {
                                    warn!("MFT_MESSAGE_SET_D3D_MANAGER failed; using CPU NV12 path");
                                }
                            }
                        }
                    }
                }

                // Resolve stream IDs (usually 0, 0)
                let mut input_stream_id = 0u32;
                let mut output_stream_id = 0u32;
                let mut in_ids = [0u32; 1];
                let mut out_ids = [0u32; 1];
                if mft.GetStreamIDs(&mut in_ids, &mut out_ids).is_ok() {
                    input_stream_id = in_ids[0];
                    output_stream_id = out_ids[0];
                }

                let bitrate_bps = bitrate_kbps.saturating_mul(1000);
                let out_subtype = match codec {
                    VideoCodec::H264 => MFVideoFormat_H264,
                    VideoCodec::Hevc => MFVideoFormat_HEVC,
                };
                let profile = match codec {
                    VideoCodec::H264 => eAVEncH264VProfile_High.0 as u32,
                    VideoCodec::Hevc => eAVEncH265VProfile_Main_420_8.0 as u32,
                };

                // Configure Output Type FIRST (required by H.264 / HEVC MFTs)
                let out_type: IMFMediaType = MFCreateMediaType()?;
                out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                out_type.SetGUID(&MF_MT_SUBTYPE, &out_subtype)?;
                out_type.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps)?;
                out_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height))?;
                out_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))?;
                out_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))?;
                out_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                let _ = out_type.SetUINT32(&MF_MT_MPEG2_PROFILE, profile);
                mft.SetOutputType(output_stream_id, &out_type, 0)
                    .with_context(|| format!("SetOutputType({}) failed", codec.label()))?;

                // Configure Input Type (NV12)
                let in_type: IMFMediaType = MFCreateMediaType()?;
                in_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                in_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
                in_type.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height))?;
                in_type.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))?;
                in_type.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))?;
                in_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                mft.SetInputType(input_stream_id, &in_type, 0)
                    .context("SetInputType(NV12) failed")?;

                // Configure low-latency encoding parameters via ICodecAPI
                let codec_api: Option<ICodecAPI> = mft.cast().ok();
                if let Some(ref api) = codec_api {
                    let _ = api.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
                    let _ = api.SetValue(&CODECAPI_AVEncCommonQualityVsSpeed, &VARIANT::from(0u32));
                    let _ = api.SetValue(
                        &CODECAPI_AVEncCommonRateControlMode,
                        &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
                    );
                    let _ = api.SetValue(
                        &CODECAPI_AVEncCommonMeanBitRate,
                        &VARIANT::from(bitrate_bps),
                    );
                    // Tight VBV buffer (~2 frames) to prevent burst queuing over USB-C
                    let vbv_bytes = (bitrate_bps / 8 / 15).max(65_536);
                    let _ = api.SetValue(
                        &CODECAPI_AVEncCommonBufferSize,
                        &VARIANT::from(vbv_bytes),
                    );
                    let _ = api.SetValue(&CODECAPI_AVEncMPVGOPSize, &VARIANT::from(fps * 2));
                    let _ = api.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &VARIANT::from(0u32));
                }

                let stream_info = mft
                    .GetOutputStreamInfo(output_stream_id)
                    .context("GetOutputStreamInfo failed")?;
                let mft_provides_samples =
                    (stream_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
                let output_buffer_size = stream_info.cbSize.max(1024 * 1024);

                let event_gen: Option<IMFMediaEventGenerator> = if is_async {
                    mft.cast().ok()
                } else {
                    None
                };

                mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
                mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;

                info!(
                    "{} encoder ready: {}x{} @ {}fps, {} kbps, async={}",
                    codec.label(),
                    width,
                    height,
                    fps,
                    bitrate_kbps,
                    is_async
                );

                Ok(Self {
                    codec,
                    mft,
                    codec_api,
                    event_gen,
                    _dxgi_manager: dxgi_manager,
                    gpu_input_enabled,
                    is_async,
                    pending_inputs: 0,
                    mft_provides_samples,
                    output_buffer_size,
                    output_stream_id,
                    input_stream_id,
                    width,
                    height,
                    fps,
                })
            }
        }

        pub fn codec(&self) -> VideoCodec {
            self.codec
        }

        pub fn is_gpu_input(&self) -> bool {
            self.gpu_input_enabled
        }

        unsafe fn create_encoder_mft(codec: VideoCodec) -> Result<(IMFTransform, &'static str)> {
            let output_subtype = match codec {
                VideoCodec::H264 => MFVideoFormat_H264,
                VideoCodec::Hevc => MFVideoFormat_HEVC,
            };
            let input_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_NV12,
            };
            let output_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: output_subtype,
            };

            let mut activates: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0u32;

            if MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
                Some(&input_info),
                Some(&output_info),
                &mut activates,
                &mut count,
            )
            .is_ok()
                && count > 0
                && !activates.is_null()
            {
                let slice = std::slice::from_raw_parts_mut(activates, count as usize);
                let mut chosen: Option<IMFTransform> = None;
                for act_opt in slice.iter() {
                    if let Some(act) = act_opt {
                        if let Ok(mft) = act.ActivateObject::<IMFTransform>() {
                            chosen = Some(mft);
                            break;
                        }
                    }
                }
                for act_opt in slice.iter_mut() {
                    std::ptr::drop_in_place(act_opt);
                }
                CoTaskMemFree(Some(activates as *const _));

                if let Some(mft) = chosen {
                    let label = match codec {
                        VideoCodec::H264 => "Hardware H.264 MFT",
                        VideoCodec::Hevc => "Hardware HEVC MFT",
                    };
                    return Ok((mft, label));
                }
            } else if !activates.is_null() {
                CoTaskMemFree(Some(activates as *const _));
            }

            if codec == VideoCodec::Hevc {
                bail!("no hardware HEVC MFT available");
            }

            warn!("no hardware H.264 MFT available, falling back to software MSH264EncoderMFT");
            let unk: IUnknown = CoCreateInstance(
                &CLSID_MSH264EncoderMFT,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .context("CoCreateInstance(CLSID_MSH264EncoderMFT) failed")?;
            let mft: IMFTransform = unk.cast().context("cast IMFTransform failed")?;
            Ok((mft, "Software MSH264EncoderMFT"))
        }

        fn build_input_sample(&self, nv12_data: &[u8], timestamp_100ns: i64) -> Result<IMFSample> {
            unsafe {
                let sample: IMFSample = MFCreateSample()?;
                let buffer = MFCreateMemoryBuffer(nv12_data.len() as u32)?;
                let mut dst_ptr: *mut u8 = std::ptr::null_mut();
                buffer.Lock(&mut dst_ptr, None, None)?;
                std::ptr::copy_nonoverlapping(nv12_data.as_ptr(), dst_ptr, nv12_data.len());
                buffer.Unlock()?;
                buffer.SetCurrentLength(nv12_data.len() as u32)?;
                sample.AddBuffer(&buffer)?;
                sample.SetSampleTime(timestamp_100ns)?;
                sample.SetSampleDuration((10_000_000i64) / (self.fps.max(1) as i64))?;
                Ok(sample)
            }
        }

        fn drain_output(&mut self) -> Result<Option<EncodedFrame>> {
            unsafe {
                for _attempt in 0..2 {
                    let mut out_bufs = [MFT_OUTPUT_DATA_BUFFER {
                        dwStreamID: self.output_stream_id,
                        pSample: ManuallyDrop::new(None),
                        dwStatus: 0,
                        pEvents: ManuallyDrop::new(None),
                    }];

                    if !self.mft_provides_samples {
                        let sample: IMFSample = MFCreateSample()?;
                        let mem = MFCreateMemoryBuffer(self.output_buffer_size)?;
                        sample.AddBuffer(&mem)?;
                        out_bufs[0].pSample = ManuallyDrop::new(Some(sample));
                    }

                    let mut status = 0u32;
                    let res = self.mft.ProcessOutput(0, &mut out_bufs, &mut status);

                    // Retrieve and drop any COM references returned inside ManuallyDrop
                    let sample_opt = ManuallyDrop::take(&mut out_bufs[0].pSample);
                    let _events_opt = ManuallyDrop::take(&mut out_bufs[0].pEvents);

                    match res {
                        Ok(()) => {
                            let Some(sample) = sample_opt else {
                                return Ok(None);
                            };
                            let buf = sample.ConvertToContiguousBuffer()?;
                            let mut ptr: *mut u8 = std::ptr::null_mut();
                            let mut max_len = 0u32;
                            let mut cur_len = 0u32;
                            buf.Lock(&mut ptr, Some(&mut max_len), Some(&mut cur_len))?;
                            let data = std::slice::from_raw_parts(ptr, cur_len as usize).to_vec();
                            buf.Unlock()?;

                            if data.is_empty() {
                                return Ok(None);
                            }
                            let (is_keyframe, has_sps_pps) = scan_video_flags(self.codec, &data);
                            return Ok(Some(EncodedFrame {
                                data,
                                is_keyframe,
                                has_sps_pps,
                            }));
                        }
                        Err(err) => {
                            let code = err.code().0 as u32;
                            // MF_E_TRANSFORM_NEED_MORE_INPUT = 0xC00D6D72
                            if code == 0xC00D6D72 {
                                return Ok(None);
                            }
                            // MF_E_TRANSFORM_STREAM_CHANGE = 0xC00D6D61
                            // Hardware MFTs (e.g. Intel QuickSync) emit this on the first frame
                            // to signal updated output media type (SPS/PPS / stride / buffer size).
                            if code == 0xC00D6D61 {
                                debug!("H.264 MFT signaled stream change; renegotiating output type");
                                let new_out_type = self
                                    .mft
                                    .GetOutputAvailableType(self.output_stream_id, 0)
                                    .context("GetOutputAvailableType after stream change failed")?;
                                self.mft
                                    .SetOutputType(self.output_stream_id, &new_out_type, 0)
                                    .context("SetOutputType after stream change failed")?;
                                let stream_info = self
                                    .mft
                                    .GetOutputStreamInfo(self.output_stream_id)
                                    .context("GetOutputStreamInfo after stream change failed")?;
                                self.mft_provides_samples = (stream_info.dwFlags
                                    & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32)
                                    != 0;
                                self.output_buffer_size = stream_info.cbSize.max(1024 * 1024);
                                // Async MFTs authorize only ONE ProcessOutput per METransformHaveOutput;
                                // return Ok(None) so the event loop waits for the next METransformHaveOutput.
                                if self.is_async {
                                    return Ok(None);
                                }
                                continue;
                            }
                            bail!("ProcessOutput failed: {err}");
                        }
                    }
                }
                Ok(None)
            }
        }

        fn build_d3d11_input_sample(
            &self,
            tex: &ID3D11Texture2D,
            timestamp_100ns: i64,
        ) -> Result<IMFSample> {
            unsafe {
                let sample: IMFSample = MFCreateSample()?;
                let buffer =
                    MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, tex, 0, false)
                        .context("MFCreateDXGISurfaceBuffer failed")?;
                if let Ok(buf2d) = buffer.cast::<IMF2DBuffer>() {
                    if let Ok(len) = buf2d.GetContiguousLength() {
                        let _ = buffer.SetCurrentLength(len);
                    }
                }
                sample.AddBuffer(&buffer)?;
                sample.SetSampleTime(timestamp_100ns)?;
                sample.SetSampleDuration((10_000_000i64) / (self.fps.max(1) as i64))?;
                Ok(sample)
            }
        }

        pub fn encode_d3d11_texture(
            &mut self,
            tex: &ID3D11Texture2D,
            timestamp_100ns: i64,
            force_keyframe: bool,
        ) -> Result<Option<EncodedFrame>> {
            let sample = self.build_d3d11_input_sample(tex, timestamp_100ns)?;
            self.encode_sample(sample, force_keyframe)
        }

        pub fn encode_nv12(
            &mut self,
            nv12_data: &[u8],
            timestamp_100ns: i64,
            force_keyframe: bool,
        ) -> Result<Option<EncodedFrame>> {
            let expected = (self.width as usize) * (self.height as usize) * 3 / 2;
            if nv12_data.len() != expected {
                bail!(
                    "unexpected NV12 buffer size: got {}, expected {}",
                    nv12_data.len(),
                    expected
                );
            }
            let sample = self.build_input_sample(nv12_data, timestamp_100ns)?;
            self.encode_sample(sample, force_keyframe)
        }

        fn encode_sample(
            &mut self,
            sample: IMFSample,
            force_keyframe: bool,
        ) -> Result<Option<EncodedFrame>> {
            if force_keyframe {
                if let Some(ref api) = self.codec_api {
                    unsafe {
                        let _ = api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
                    }
                }
            }

            if self.is_async {
                let Some(eg) = self.event_gen.clone() else {
                    bail!("async MFT missing IMFMediaEventGenerator");
                };

                // Poll pending events to see if encoder needs input or already has output
                let mut latest_frame: Option<EncodedFrame> = None;
                let mut input_sent = false;

                for _ in 0..16 {
                    if self.pending_inputs > 0 && !input_sent {
                        unsafe {
                            self.mft.ProcessInput(self.input_stream_id, &sample, 0)?;
                        }
                        self.pending_inputs -= 1;
                        input_sent = true;
                    }

                    let ev = unsafe {
                        if input_sent && latest_frame.is_some() {
                            eg.GetEvent(MF_EVENT_FLAG_NO_WAIT)
                        } else {
                            eg.GetEvent(MF_EVENT_FLAG_NONE)
                        }
                    };
                    let Ok(ev) = ev else {
                        break;
                    };
                    let ev_type = unsafe { ev.GetType()? };
                    if ev_type == METransformNeedInput.0 as u32 {
                        if !input_sent {
                            unsafe {
                                self.mft.ProcessInput(self.input_stream_id, &sample, 0)?;
                            }
                            input_sent = true;
                        } else {
                            self.pending_inputs += 1;
                        }
                    } else if ev_type == METransformHaveOutput.0 as u32 {
                        if let Some(frame) = self.drain_output()? {
                            latest_frame = Some(frame);
                        }
                        if input_sent && latest_frame.is_some() {
                            break;
                        }
                    }
                }
                Ok(latest_frame)
            } else {
                unsafe {
                    self.mft
                        .ProcessInput(self.input_stream_id, &sample, 0)
                        .context("ProcessInput failed")?;
                }
                self.drain_output()
            }
        }
    }

    impl Drop for VideoEncoder {
        fn drop(&mut self) {
            unsafe {
                let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
                let _ = self
                    .mft
                    .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
                let _ = MFShutdown();
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{EncodedFrame, VideoCodec};
    use anyhow::{bail, Result};

    pub struct VideoEncoder {
        codec: VideoCodec,
    }

    impl VideoEncoder {
        pub fn new(
            codec: VideoCodec,
            _width: u32,
            _height: u32,
            _fps: u32,
            _bitrate_kbps: u32,
        ) -> Result<Self> {
            let _ = codec;
            bail!("Media Foundation video encoder is only supported on Windows")
        }

        pub fn codec(&self) -> VideoCodec {
            self.codec
        }

        pub fn encode_nv12(
            &mut self,
            _nv12_data: &[u8],
            _timestamp_100ns: i64,
            _force_keyframe: bool,
        ) -> Result<Option<EncodedFrame>> {
            bail!("Media Foundation video encoder is only supported on Windows")
        }
    }
}

pub use platform::VideoEncoder;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_sps_pps_and_idr_flags() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&[0, 0, 0, 1, 0x67, 0x64, 0x00, 0x29]); // SPS
        buf.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xEE, 0x3C, 0x80]); // PPS
        buf.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x88, 0x84]); // IDR
        assert_eq!(scan_annexb_flags(&buf), (true, true));

        let p_frame = [0, 0, 1, 0x41, 0x9A, 0x22];
        assert_eq!(scan_annexb_flags(&p_frame), (false, false));
    }

    #[test]
    fn scans_hevc_vps_sps_pps_and_irap_flags() {
        let mut kf = Vec::new();
        kf.extend_from_slice(&[0, 0, 0, 1, 32 << 1, 0x01, 0x0C, 0x01]); // VPS
        kf.extend_from_slice(&[0, 0, 1, 33 << 1, 0x01, 0x42, 0x01]); // SPS
        kf.extend_from_slice(&[0, 0, 0, 1, 34 << 1, 0x01, 0xC0]); // PPS
        kf.extend_from_slice(&[0, 0, 0, 1, 19 << 1, 0x01, 0xAF, 0x01]); // IDR_W_RADL
        assert_eq!(scan_hevc_annexb_flags(&kf), (true, true));
        assert_eq!(scan_video_flags(VideoCodec::Hevc, &kf), (true, true));

        let p_frame = [0, 0, 0, 1, 1 << 1, 0x01, 0x22, 0x33]; // TRAIL_R
        assert_eq!(scan_hevc_annexb_flags(&p_frame), (false, false));
        assert_eq!(scan_video_flags(VideoCodec::Hevc, &p_frame), (false, false));
    }
}
