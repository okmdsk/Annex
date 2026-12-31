//! DXGI Desktop Duplication capture, hardware cursor compositing, and BT.709 BGRA -> NV12 conversion.

use crate::input::MonitorRect;
use crate::protocol::{
    CursorPosPayload, CursorShapePayload, CURSOR_FORMAT_BGRA_ALPHA, CURSOR_FORMAT_BGRA_MASKED,
    MAX_CURSOR_DIM,
};

#[derive(Debug, Default)]
pub struct CursorUpdate {
    pub shape: Option<CursorShapePayload>,
    pub pos: Option<CursorPosPayload>,
}

/// Converts raw DXGI pointer shape bytes into an AnnexWire `CursorShapePayload`
/// (BGRA8 alpha or BGRA8 masked format).
/// Matches DXGI_OUTDUPL_POINTER_SHAPE_TYPE values: 1 = MONOCHROME, 2 = COLOR, 4 = MASKED_COLOR.
pub fn convert_dxgi_pointer_shape(
    shape_type: u32,
    width: u32,
    height: u32,
    pitch: u32,
    hotspot_x: i32,
    hotspot_y: i32,
    data: &[u8],
) -> Option<CursorShapePayload> {
    const POINTER_TYPE_MONOCHROME: u32 = 1;
    const POINTER_TYPE_COLOR: u32 = 2;
    const POINTER_TYPE_MASKED_COLOR: u32 = 4;

    let max_dim = MAX_CURSOR_DIM as u32;
    let cw = width as usize;
    let cpitch = pitch as usize;
    if cw == 0 || width > max_dim || data.is_empty() {
        return None;
    }

    let hs_x = hotspot_x.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    let hs_y = hotspot_y.clamp(i16::MIN as i32, i16::MAX as i32) as i16;

    match shape_type {
        POINTER_TYPE_COLOR => {
            let ch = height as usize;
            if ch == 0 || height > max_dim {
                return None;
            }
            let row_bytes = cw * 4;
            let mut pixels = vec![0u8; row_bytes * ch];
            for cy in 0..ch {
                let src_start = cy.checked_mul(cpitch)?;
                let src_end = src_start.checked_add(row_bytes)?;
                if src_end > data.len() {
                    return None;
                }
                let dst_start = cy * row_bytes;
                pixels[dst_start..dst_start + row_bytes]
                    .copy_from_slice(&data[src_start..src_end]);
            }
            Some(CursorShapePayload {
                width: width as u16,
                height: height as u16,
                hotspot_x: hs_x,
                hotspot_y: hs_y,
                format: CURSOR_FORMAT_BGRA_ALPHA,
                pixels,
            })
        }
        POINTER_TYPE_MONOCHROME => {
            let real_h = (height / 2) as usize;
            if real_h == 0 || real_h as u32 > max_dim {
                return None;
            }
            let min_row_bytes = cw.div_ceil(8);
            if cpitch < min_row_bytes {
                return None;
            }
            let mut pixels = vec![0u8; cw * real_h * 4];
            for cy in 0..real_h {
                for cx in 0..cw {
                    let byte_idx = cx / 8;
                    let bit = 0x80u8 >> (cx % 8);
                    let and_idx = cy * cpitch + byte_idx;
                    let xor_idx = (cy + real_h) * cpitch + byte_idx;
                    if xor_idx >= data.len() {
                        return None;
                    }
                    let and_bit = (data[and_idx] & bit) != 0;
                    let xor_bit = (data[xor_idx] & bit) != 0;
                    let dst = (cy * cw + cx) * 4;
                    let rgba = match (and_bit, xor_bit) {
                        (false, false) => [0, 0, 0, 255],
                        (false, true) => [255, 255, 255, 255],
                        (true, true) => [255, 255, 255, 128],
                        (true, false) => [0, 0, 0, 0],
                    };
                    pixels[dst..dst + 4].copy_from_slice(&rgba);
                }
            }
            Some(CursorShapePayload {
                width: width as u16,
                height: real_h as u16,
                hotspot_x: hs_x,
                hotspot_y: hs_y,
                format: CURSOR_FORMAT_BGRA_MASKED,
                pixels,
            })
        }
        POINTER_TYPE_MASKED_COLOR => {
            let ch = height as usize;
            if ch == 0 || height > max_dim {
                return None;
            }
            let row_bytes = cw * 4;
            let mut pixels = vec![0u8; row_bytes * ch];
            for cy in 0..ch {
                for cx in 0..cw {
                    let sp = cy.checked_mul(cpitch)?.checked_add(cx * 4)?;
                    if sp + 3 >= data.len() {
                        return None;
                    }
                    let b = data[sp];
                    let g = data[sp + 1];
                    let r = data[sp + 2];
                    let a = data[sp + 3];
                    let dst = (cy * cw + cx) * 4;
                    let px = if a == 0 {
                        [b, g, r, 255]
                    } else if b == 0 && g == 0 && r == 0 {
                        [0, 0, 0, 0]
                    } else {
                        [b, g, r, 128]
                    };
                    pixels[dst..dst + 4].copy_from_slice(&px);
                }
            }
            Some(CursorShapePayload {
                width: width as u16,
                height: height as u16,
                hotspot_x: hs_x,
                hotspot_y: hs_y,
                format: CURSOR_FORMAT_BGRA_MASKED,
                pixels,
            })
        }
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub index: usize,
    pub adapter_index: u32,
    pub output_index: u32,
    pub name: String,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub width: u32,
    pub height: u32,
    pub is_primary: bool,
}

impl MonitorInfo {
    pub fn rect(&self) -> MonitorRect {
        MonitorRect {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
}

/// Chooses the requested monitor index, or automatically picks an extended iPad Air 11-inch display.
pub fn select_best_monitor(monitors: &[MonitorInfo], requested: Option<usize>) -> Option<usize> {
    if monitors.is_empty() {
        return None;
    }
    if let Some(idx) = requested {
        if monitors.iter().any(|m| m.index == idx) {
            return Some(idx);
        }
        return None;
    }

    const IPAD_AIR_11_SIZES: [(u32, u32); 3] = [(2360, 1640), (1770, 1230), (1180, 820)];

    if let Some(m) = monitors
        .iter()
        .find(|m| !m.is_primary && IPAD_AIR_11_SIZES.contains(&(m.width, m.height)))
    {
        return Some(m.index);
    }
    if let Some(m) = monitors.iter().find(|m| !m.is_primary) {
        return Some(m.index);
    }
    Some(monitors[0].index)
}

/// Ensures even dimensions for H.264 YUV 4:2:0 (NV12) encoding.
pub fn even_dim(v: u32) -> u32 {
    (v & !1).max(2)
}

/// Converts a BGRA8 buffer (with row pitch `src_stride`) into tightly packed BT.709 limited-range NV12.
/// Uses multi-threaded horizontal strips and a branch-free 2x2 fast path when `(src_w, src_h) == (dst_w, dst_h)`.
pub fn bgra_to_nv12_bt709(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    src_stride: usize,
    dst_w: usize,
    dst_h: usize,
    out_nv12: &mut Vec<u8>,
) {
    let y_size = dst_w * dst_h;
    let uv_size = dst_w * (dst_h / 2);
    out_nv12.resize(y_size + uv_size, 0);

    let (y_plane, uv_plane) = out_nv12.split_at_mut(y_size);
    let same_size = src_w == dst_w && src_h == dst_h;

    let convert_band = |y_start: usize, y_end: usize, y_slice: &mut [u8], uv_slice: &mut [u8]| {
        if same_size {
            let pairs_x = dst_w / 2;
            for local_y in (0..(y_end - y_start)).step_by(2) {
                let y0 = y_start + local_y;
                let src_row0 = y0 * src_stride;
                let src_row1 = (y0 + 1) * src_stride;
                let y_row0 = local_y * dst_w;
                let y_row1 = (local_y + 1) * dst_w;
                let uv_row = (local_y / 2) * dst_w;

                for px in 0..pairs_x {
                    let x0 = px * 2;
                    let p00 = src_row0 + x0 * 4;
                    let p01 = p00 + 4;
                    let p10 = src_row1 + x0 * 4;
                    let p11 = p10 + 4;

                    let b00 = src[p00] as i32;
                    let g00 = src[p00 + 1] as i32;
                    let r00 = src[p00 + 2] as i32;

                    let b01 = src[p01] as i32;
                    let g01 = src[p01 + 1] as i32;
                    let r01 = src[p01 + 2] as i32;

                    let b10 = src[p10] as i32;
                    let g10 = src[p10 + 1] as i32;
                    let r10 = src[p10 + 2] as i32;

                    let b11 = src[p11] as i32;
                    let g11 = src[p11 + 1] as i32;
                    let r11 = src[p11 + 2] as i32;

                    y_slice[y_row0 + x0] = (((47 * r00 + 157 * g00 + 16 * b00 + 128) >> 8) + 16).clamp(16, 235) as u8;
                    y_slice[y_row0 + x0 + 1] = (((47 * r01 + 157 * g01 + 16 * b01 + 128) >> 8) + 16).clamp(16, 235) as u8;
                    y_slice[y_row1 + x0] = (((47 * r10 + 157 * g10 + 16 * b10 + 128) >> 8) + 16).clamp(16, 235) as u8;
                    y_slice[y_row1 + x0 + 1] = (((47 * r11 + 157 * g11 + 16 * b11 + 128) >> 8) + 16).clamp(16, 235) as u8;

                    let u_val = ((-26 * r00 - 87 * g00 + 112 * b00 + 128) >> 8) + 128;
                    let v_val = ((112 * r00 - 102 * g00 - 10 * b00 + 128) >> 8) + 128;
                    uv_slice[uv_row + x0] = u_val.clamp(16, 240) as u8;
                    uv_slice[uv_row + x0 + 1] = v_val.clamp(16, 240) as u8;
                }
            }
        } else {
            for local_y in 0..(y_end - y_start) {
                let y = y_start + local_y;
                let sy = (y * src_h) / dst_h;
                let src_row = sy * src_stride;
                let y_row = local_y * dst_w;

                if y % 2 == 0 {
                    let uv_row = (local_y / 2) * dst_w;
                    for x in 0..dst_w {
                        let sx = (x * src_w) / dst_w;
                        let p = src_row + sx * 4;
                        let b = src[p] as i32;
                        let g = src[p + 1] as i32;
                        let r = src[p + 2] as i32;

                        let y_val = ((47 * r + 157 * g + 16 * b + 128) >> 8) + 16;
                        y_slice[y_row + x] = y_val.clamp(16, 235) as u8;

                        if x % 2 == 0 {
                            let u_val = ((-26 * r - 87 * g + 112 * b + 128) >> 8) + 128;
                            let v_val = ((112 * r - 102 * g - 10 * b + 128) >> 8) + 128;
                            uv_slice[uv_row + x] = u_val.clamp(16, 240) as u8;
                            uv_slice[uv_row + x + 1] = v_val.clamp(16, 240) as u8;
                        }
                    }
                } else {
                    for x in 0..dst_w {
                        let sx = (x * src_w) / dst_w;
                        let p = src_row + sx * 4;
                        let b = src[p] as i32;
                        let g = src[p + 1] as i32;
                        let r = src[p + 2] as i32;

                        let y_val = ((47 * r + 157 * g + 16 * b + 128) >> 8) + 16;
                        y_slice[y_row + x] = y_val.clamp(16, 235) as u8;
                    }
                }
            }
        }
    };

    let num_threads = if dst_h >= 240 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 8)
    } else {
        1
    };

    if num_threads <= 1 {
        convert_band(0, dst_h, y_plane, uv_plane);
        return;
    }

    // Divide rows into even-sized horizontal bands so Y and UV slices align cleanly
    let pairs_total = dst_h / 2;
    let pairs_per_band = pairs_total.div_ceil(num_threads);

    std::thread::scope(|s| {
        let mut y_rem = y_plane;
        let mut uv_rem = uv_plane;
        let mut y_cur = 0usize;

        while y_cur < dst_h {
            let rows = (pairs_per_band * 2).min(dst_h - y_cur);
            let (y_band, y_rest) = y_rem.split_at_mut(rows * dst_w);
            let (uv_band, uv_rest) = uv_rem.split_at_mut((rows / 2) * dst_w);
            y_rem = y_rest;
            uv_rem = uv_rest;

            let y_start = y_cur;
            let y_end = y_cur + rows;
            y_cur = y_end;

            s.spawn(move || {
                convert_band(y_start, y_end, y_band, uv_band);
            });
        }
    });
}

#[cfg(windows)]
mod platform {
    use super::{
        bgra_to_nv12_bt709, convert_dxgi_pointer_shape, even_dim, CursorUpdate, MonitorInfo,
    };
    use crate::protocol::CursorPosPayload;
    use anyhow::{bail, Context, Result};
    use tracing::{info, warn};
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::Foundation::{BOOL, HMODULE, HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
        ID3D11VideoContext, ID3D11VideoDevice, ID3D11VideoProcessor,
        ID3D11VideoProcessorEnumerator, ID3D11VideoProcessorInputView,
        ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET, D3D11_BOX,
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_SDK_VERSION,
        D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
        D3D11_USAGE_STAGING, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
        D3D11_VIDEO_PROCESSOR_COLOR_SPACE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
        D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0,
        D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        D3D11_VPIV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2D,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
        DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
        DXGI_OUTDUPL_POINTER_SHAPE_INFO, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR,
        DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME,
    };
    use windows::Win32::Graphics::Gdi::{
        ChangeDisplaySettingsExW, EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint,
        CDS_UPDATEREGISTRY, DEVMODEW, DISP_CHANGE_SUCCESSFUL, ENUM_DISPLAY_SETTINGS_MODE,
        MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowPlacement, GetWindowRect, IsWindowVisible,
        SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE,
        SW_SHOWMAXIMIZED, WINDOWPLACEMENT,
    };

    /// Attempts to change the Windows display resolution of `device_name` (e.g. `\\.\DISPLAY5`)
    /// to `(width, height)` (preferring `fps` Hz). Returns `true` if Windows accepted the change.
    pub fn set_monitor_resolution(device_name: &str, width: u32, height: u32, fps: u32) -> bool {
        let wide: Vec<u16> = device_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut exact_match: Option<DEVMODEW> = None;
        let mut size_match: Option<DEVMODEW> = None;

        unsafe {
            let mut mode_idx = 0u32;
            loop {
                let mut dm = DEVMODEW {
                    dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                if !EnumDisplaySettingsW(
                    PCWSTR(wide.as_ptr()),
                    ENUM_DISPLAY_SETTINGS_MODE(mode_idx),
                    &mut dm,
                )
                .as_bool()
                {
                    break;
                }
                if dm.dmPelsWidth == width && dm.dmPelsHeight == height {
                    if dm.dmDisplayFrequency == fps {
                        exact_match = Some(dm);
                        break;
                    }
                    if size_match.is_none() {
                        size_match = Some(dm);
                    }
                }
                mode_idx += 1;
            }

            let Some(chosen) = exact_match.or(size_match) else {
                warn!(
                    "display {} does not expose mode {}x{} (check vdd_settings.xml)",
                    device_name, width, height
                );
                return false;
            };

            let res = ChangeDisplaySettingsExW(
                PCWSTR(wide.as_ptr()),
                Some(&chosen),
                None,
                CDS_UPDATEREGISTRY,
                None,
            );
            if res == DISP_CHANGE_SUCCESSFUL {
                info!(
                    "switched display {} resolution to {}x{} @ {}Hz",
                    device_name, chosen.dmPelsWidth, chosen.dmPelsHeight, chosen.dmDisplayFrequency
                );
                true
            } else {
                warn!(
                    "ChangeDisplaySettingsExW({}, {}x{}) failed with code {}",
                    device_name, width, height, res.0
                );
                false
            }
        }
    }

    /// Moves all visible top-level windows currently located on `virtual_rect`
    /// back onto the primary monitor's work area so they are never stranded off-screen
    /// when the iPad disconnects.
    pub fn rescue_windows_to_primary(virtual_rect: crate::input::MonitorRect) -> usize {
        struct RescueCtx {
            vrect: crate::input::MonitorRect,
            work: RECT,
            moved: usize,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut RescueCtx);
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }

            let mut class_buf = [0u16; 64];
            let class_len = GetClassNameW(hwnd, &mut class_buf) as usize;
            let class_name = String::from_utf16_lossy(&class_buf[..class_len]);
            if matches!(
                class_name.as_str(),
                "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "Progman"
                    | "WorkerW"
                    | "Windows.UI.Core.CoreWindow"
            ) {
                return BOOL(1);
            }

            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_err() {
                return BOOL(1);
            }
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w <= 0 || h <= 0 {
                return BOOL(1);
            }

            let cx = rect.left + w / 2;
            let cy = rect.top + h / 2;
            let on_virtual = cx >= ctx.vrect.left
                && cx < ctx.vrect.right
                && cy >= ctx.vrect.top
                && cy < ctx.vrect.bottom;
            if !on_virtual {
                return BOOL(1);
            }

            let work_w = (ctx.work.right - ctx.work.left).max(320);
            let work_h = (ctx.work.bottom - ctx.work.top).max(240);

            let mut wp = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            let is_maximized = GetWindowPlacement(hwnd, &mut wp).is_ok()
                && wp.showCmd == SW_SHOWMAXIMIZED.0 as u32;

            if is_maximized {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    ctx.work.left + 40,
                    ctx.work.top + 40,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
            } else {
                let new_w = w.min(work_w);
                let new_h = h.min(work_h);
                let rel_x = ((rect.left - ctx.vrect.left) as f64 / ctx.vrect.width() as f64)
                    .clamp(0.0, 0.85);
                let rel_y = ((rect.top - ctx.vrect.top) as f64 / ctx.vrect.height() as f64)
                    .clamp(0.0, 0.85);
                let max_x = (ctx.work.right - new_w).max(ctx.work.left);
                let max_y = (ctx.work.bottom - new_h).max(ctx.work.top);
                let new_x = (ctx.work.left + (rel_x * work_w as f64) as i32)
                    .clamp(ctx.work.left, max_x);
                let new_y = (ctx.work.top + (rel_y * work_h as f64) as i32)
                    .clamp(ctx.work.top, max_y);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    new_x,
                    new_y,
                    new_w,
                    new_h,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }

            ctx.moved += 1;
            BOOL(1)
        }

        unsafe {
            let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
                return 0;
            }

            let mut ctx = RescueCtx {
                vrect: virtual_rect,
                work: mi.rcWork,
                moved: 0,
            };
            let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut RescueCtx as isize));
            if ctx.moved > 0 {
                info!(
                    "moved {} window(s) from virtual display back to primary monitor",
                    ctx.moved
                );
            }
            ctx.moved
        }
    }

    pub fn enumerate_monitors() -> Result<Vec<MonitorInfo>> {
        let mut monitors = Vec::new();
        let mut global_index = 0usize;

        unsafe {
            let factory: IDXGIFactory1 =
                CreateDXGIFactory1().context("CreateDXGIFactory1 failed")?;

            let mut adapter_index = 0u32;
            while let Ok(adapter) = factory.EnumAdapters1(adapter_index) {
                let mut output_index = 0u32;
                while let Ok(output) = adapter.EnumOutputs(output_index) {
                    if let Ok(desc) = output.GetDesc() {
                        if desc.AttachedToDesktop.as_bool() {
                            let name_end = desc
                                .DeviceName
                                .iter()
                                .position(|&c| c == 0)
                                .unwrap_or(desc.DeviceName.len());
                            let name = String::from_utf16_lossy(&desc.DeviceName[..name_end]);
                            let rc = desc.DesktopCoordinates;
                            let width = (rc.right - rc.left).max(0) as u32;
                            let height = (rc.bottom - rc.top).max(0) as u32;
                            let is_primary = rc.left == 0 && rc.top == 0;

                            monitors.push(MonitorInfo {
                                index: global_index,
                                adapter_index,
                                output_index,
                                name,
                                left: rc.left,
                                top: rc.top,
                                right: rc.right,
                                bottom: rc.bottom,
                                width,
                                height,
                                is_primary,
                            });
                            global_index += 1;
                        }
                    }
                    output_index += 1;
                }
                adapter_index += 1;
            }
        }

        Ok(monitors)
    }

    struct CursorState {
        visible: bool,
        x: i32,
        y: i32,
        shape_info: DXGI_OUTDUPL_POINTER_SHAPE_INFO,
        shape_data: Vec<u8>,
    }

    impl Default for CursorState {
        fn default() -> Self {
            Self {
                visible: false,
                x: 0,
                y: 0,
                shape_info: DXGI_OUTDUPL_POINTER_SHAPE_INFO::default(),
                shape_data: Vec::new(),
            }
        }
    }

    struct GpuNv12Converter {
        _video_device: ID3D11VideoDevice,
        video_context: ID3D11VideoContext,
        _enumerator: ID3D11VideoProcessorEnumerator,
        processor: ID3D11VideoProcessor,
        bgra_base: ID3D11Texture2D,
        bgra_base_view: ID3D11VideoProcessorInputView,
        bgra_work: ID3D11Texture2D,
        bgra_work_view: ID3D11VideoProcessorInputView,
        nv12_pool: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
        pool_idx: usize,
        cursor_staging: ID3D11Texture2D,
        cursor_tmp: Vec<u8>,
        src_w: u32,
        src_h: u32,
        dst_w: u32,
        dst_h: u32,
    }

    impl GpuNv12Converter {
        const CURSOR_STAGING_SIZE: u32 = 128;

        fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
            src_w: u32,
            src_h: u32,
            dst_w: u32,
            dst_h: u32,
        ) -> Result<Self> {
            unsafe {
                let video_device: ID3D11VideoDevice = device
                    .cast()
                    .context("D3D11Device does not support ID3D11VideoDevice")?;
                let video_context: ID3D11VideoContext = context
                    .cast()
                    .context("D3D11DeviceContext does not support ID3D11VideoContext")?;

                let content_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                    InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                    InputFrameRate: DXGI_RATIONAL {
                        Numerator: 60,
                        Denominator: 1,
                    },
                    InputWidth: src_w,
                    InputHeight: src_h,
                    OutputFrameRate: DXGI_RATIONAL {
                        Numerator: 60,
                        Denominator: 1,
                    },
                    OutputWidth: dst_w,
                    OutputHeight: dst_h,
                    Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
                };

                let enumerator = video_device
                    .CreateVideoProcessorEnumerator(&content_desc)
                    .context("CreateVideoProcessorEnumerator failed")?;
                let processor = video_device
                    .CreateVideoProcessor(&enumerator, 0)
                    .context("CreateVideoProcessor failed")?;

                // Configure BT.709 limited-range NV12 output color space
                let mut out_cs = D3D11_VIDEO_PROCESSOR_COLOR_SPACE::default();
                // Bit 0: Usage (0=playback), Bit 1: RGB_Range (0=full), Bit 2: YCbCr_Matrix (1=BT.709),
                // Bit 3: YCbCr_xvYCC (0), Bit 4..5: Nominal_Range (1=16..235 studio)
                out_cs._bitfield = (1 << 2) | (1 << 4);
                video_context.VideoProcessorSetOutputColorSpace(&processor, &out_cs);

                let bgra_desc = D3D11_TEXTURE2D_DESC {
                    Width: src_w,
                    Height: src_h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                };
                let mut bgra_base = None;
                device.CreateTexture2D(&bgra_desc, None, Some(&mut bgra_base))?;
                let bgra_base = bgra_base.context("bgra_base texture null")?;

                let mut bgra_work = None;
                device.CreateTexture2D(&bgra_desc, None, Some(&mut bgra_work))?;
                let bgra_work = bgra_work.context("bgra_work texture null")?;

                let in_view_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                    FourCC: 0,
                    ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VPIV {
                            MipSlice: 0,
                            ArraySlice: 0,
                        },
                    },
                };
                let mut bgra_base_view = None;
                video_device.CreateVideoProcessorInputView(
                    &bgra_base,
                    &enumerator,
                    &in_view_desc,
                    Some(&mut bgra_base_view),
                )?;
                let bgra_base_view = bgra_base_view.context("bgra_base_view null")?;

                let mut bgra_work_view = None;
                video_device.CreateVideoProcessorInputView(
                    &bgra_work,
                    &enumerator,
                    &in_view_desc,
                    Some(&mut bgra_work_view),
                )?;
                let bgra_work_view = bgra_work_view.context("bgra_work_view null")?;

                // Pool of 3 NV12 textures so async MFT can read previous frame while we write next
                let nv12_desc = D3D11_TEXTURE2D_DESC {
                    Width: dst_w,
                    Height: dst_h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_NV12,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                };
                let out_view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                    },
                };

                let mut nv12_pool = Vec::with_capacity(3);
                for _ in 0..3 {
                    let mut tex = None;
                    device.CreateTexture2D(&nv12_desc, None, Some(&mut tex))?;
                    let tex = tex.context("nv12 pool texture null")?;
                    let mut view = None;
                    video_device.CreateVideoProcessorOutputView(
                        &tex,
                        &enumerator,
                        &out_view_desc,
                        Some(&mut view),
                    )?;
                    let view = view.context("nv12 pool view null")?;
                    nv12_pool.push((tex, view));
                }

                // Tiny 128x128 staging texture (64 KB) for hardware cursor alpha compositing
                let cursor_desc = D3D11_TEXTURE2D_DESC {
                    Width: Self::CURSOR_STAGING_SIZE,
                    Height: Self::CURSOR_STAGING_SIZE,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut cursor_staging = None;
                device.CreateTexture2D(&cursor_desc, None, Some(&mut cursor_staging))?;
                let cursor_staging = cursor_staging.context("cursor_staging null")?;

                Ok(Self {
                    _video_device: video_device,
                    video_context,
                    _enumerator: enumerator,
                    processor,
                    bgra_base,
                    bgra_base_view,
                    bgra_work,
                    bgra_work_view,
                    nv12_pool,
                    pool_idx: 0,
                    cursor_staging,
                    cursor_tmp: Vec::new(),
                    src_w,
                    src_h,
                    dst_w,
                    dst_h,
                })
            }
        }
    }

    pub struct DesktopCapturer {
        monitor: MonitorInfo,
        dst_width: u32,
        dst_height: u32,
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        duplication: IDXGIOutputDuplication,
        staging: Option<ID3D11Texture2D>,
        gpu_converter: Option<GpuNv12Converter>,
        bgra_buffer: Vec<u8>,
        has_frame: bool,
        dirty_video: bool,
        remote_cursor: bool,
        cursor: CursorState,
        cursor_shape_dirty: bool,
        last_sent_cursor_pos: Option<CursorPosPayload>,
    }

    impl DesktopCapturer {
        pub fn new(
            monitor: MonitorInfo,
            req_width: u32,
            req_height: u32,
            remote_cursor: bool,
        ) -> Result<Self> {
            let dst_width = even_dim(if req_width > 0 { req_width } else { monitor.width });
            let dst_height = even_dim(if req_height > 0 { req_height } else { monitor.height });

            let (device, context, duplication) = Self::init_dxgi(&monitor)?;
            Ok(Self {
                monitor,
                dst_width,
                dst_height,
                device,
                context,
                duplication,
                staging: None,
                gpu_converter: None,
                bgra_buffer: Vec::new(),
                has_frame: false,
                dirty_video: false,
                remote_cursor,
                cursor: CursorState::default(),
                cursor_shape_dirty: false,
                last_sent_cursor_pos: None,
            })
        }

        pub fn output_size(&self) -> (u32, u32) {
            (self.dst_width, self.dst_height)
        }

        pub fn monitor(&self) -> &MonitorInfo {
            &self.monitor
        }

        pub fn d3d11_device(&self) -> &ID3D11Device {
            &self.device
        }

        pub fn has_pending_video(&self) -> bool {
            self.dirty_video
        }

        fn take_cursor_update(&mut self) -> CursorUpdate {
            if !self.remote_cursor {
                return CursorUpdate::default();
            }

            let mut update = CursorUpdate::default();
            let mut shape_sent = false;
            if self.cursor_shape_dirty && !self.cursor.shape_data.is_empty() {
                if let Some(shape) = convert_dxgi_pointer_shape(
                    self.cursor.shape_info.Type,
                    self.cursor.shape_info.Width,
                    self.cursor.shape_info.Height,
                    self.cursor.shape_info.Pitch,
                    self.cursor.shape_info.HotSpot.x,
                    self.cursor.shape_info.HotSpot.y,
                    &self.cursor.shape_data,
                ) {
                    update.shape = Some(shape);
                    shape_sent = true;
                }
                self.cursor_shape_dirty = false;
            }

            let pos = if self.cursor.visible {
                let sw = self.monitor.width.max(1) as f64;
                let sh = self.monitor.height.max(1) as f64;
                let sx = ((self.cursor.x as f64) * (self.dst_width as f64) / sw)
                    .round()
                    .clamp(i16::MIN as f64, i16::MAX as f64) as i16;
                let sy = ((self.cursor.y as f64) * (self.dst_height as f64) / sh)
                    .round()
                    .clamp(i16::MIN as f64, i16::MAX as f64) as i16;
                CursorPosPayload {
                    visible: true,
                    x: sx,
                    y: sy,
                }
            } else {
                CursorPosPayload {
                    visible: false,
                    x: 0,
                    y: 0,
                }
            };

            if Some(pos) != self.last_sent_cursor_pos || (shape_sent && pos.visible) {
                self.last_sent_cursor_pos = Some(pos);
                update.pos = Some(pos);
            }

            update
        }

        fn init_dxgi(
            monitor: &MonitorInfo,
        ) -> Result<(ID3D11Device, ID3D11DeviceContext, IDXGIOutputDuplication)> {
            unsafe {
                let factory: IDXGIFactory1 =
                    CreateDXGIFactory1().context("CreateDXGIFactory1 failed")?;
                let adapter: IDXGIAdapter1 = factory
                    .EnumAdapters1(monitor.adapter_index)
                    .context("EnumAdapters1 failed")?;
                let output = adapter
                    .EnumOutputs(monitor.output_index)
                    .context("EnumOutputs failed")?;
                let output1: IDXGIOutput1 = output.cast().context("cast IDXGIOutput1 failed")?;

                let mut device: Option<ID3D11Device> = None;
                let mut context: Option<ID3D11DeviceContext> = None;
                let mut level = D3D_FEATURE_LEVEL_11_0;

                let create_res = D3D11CreateDevice(
                    &adapter,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                    Some(&[D3D_FEATURE_LEVEL_11_0]),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    Some(&mut level),
                    Some(&mut context),
                );
                if create_res.is_err() {
                    D3D11CreateDevice(
                        &adapter,
                        D3D_DRIVER_TYPE_UNKNOWN,
                        HMODULE::default(),
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                        Some(&[D3D_FEATURE_LEVEL_11_0]),
                        D3D11_SDK_VERSION,
                        Some(&mut device),
                        Some(&mut level),
                        Some(&mut context),
                    )
                    .context("D3D11CreateDevice failed")?;
                }

                let device = device.context("D3D11 device was null")?;
                let context = context.context("D3D11 context was null")?;
                if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                    let _ = mt.SetMultithreadProtected(true);
                }
                let duplication = output1
                    .DuplicateOutput(&device)
                    .context("DuplicateOutput failed (ensure display is extended and not protected)")?;

                info!(
                    "DXGI duplication initialized on monitor {} ({}) {}x{}",
                    monitor.index, monitor.name, monitor.width, monitor.height
                );
                Ok((device, context, duplication))
            }
        }

        fn recreate_duplication(&mut self) -> Result<()> {
            warn!("recreating DXGI desktop duplication after access loss");
            if let Ok(monitors) = enumerate_monitors() {
                if let Some(updated) = monitors
                    .into_iter()
                    .find(|m| m.name == self.monitor.name || m.index == self.monitor.index)
                {
                    self.monitor = updated;
                    self.dst_width = even_dim(self.monitor.width);
                    self.dst_height = even_dim(self.monitor.height);
                }
            }
            let (device, context, duplication) = Self::init_dxgi(&self.monitor)?;
            self.device = device;
            self.context = context;
            self.duplication = duplication;
            self.staging = None;
            self.gpu_converter = None;
            self.has_frame = false;
            self.dirty_video = false;
            self.cursor_shape_dirty = !self.cursor.shape_data.is_empty();
            self.last_sent_cursor_pos = None;
            Ok(())
        }

        fn ensure_staging(&mut self, width: u32, height: u32) -> Result<ID3D11Texture2D> {
            if let Some(ref tex) = self.staging {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                unsafe { tex.GetDesc(&mut desc) };
                if desc.Width == width && desc.Height == height {
                    return Ok(tex.clone());
                }
            }

            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };

            let mut staging: Option<ID3D11Texture2D> = None;
            unsafe {
                self.device
                    .CreateTexture2D(&desc, None, Some(&mut staging))
                    .context("CreateTexture2D staging failed")?;
            }
            let staging = staging.context("staging texture was null")?;
            self.staging = Some(staging.clone());
            Ok(staging)
        }

        fn composite_cursor(&self, frame: &mut [u8], frame_w: usize, frame_h: usize, stride: usize) {
            Self::composite_cursor_into(&self.cursor, frame, frame_w, frame_h, stride);
        }

        fn composite_cursor_into(
            cursor: &CursorState,
            frame: &mut [u8],
            frame_w: usize,
            frame_h: usize,
            stride: usize,
        ) {
            if !cursor.visible || cursor.shape_data.is_empty() {
                return;
            }
            let cw = cursor.shape_info.Width as usize;
            let ch = cursor.shape_info.Height as usize;
            let cpitch = cursor.shape_info.Pitch as usize;
            let hotspot_x = cursor.shape_info.HotSpot.x;
            let hotspot_y = cursor.shape_info.HotSpot.y;
            let origin_x = cursor.x - hotspot_x;
            let origin_y = cursor.y - hotspot_y;
            let shape_type = cursor.shape_info.Type;
            let data = &cursor.shape_data;

            if shape_type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0 as u32 {
                for cy in 0..ch {
                    let dy = origin_y + cy as i32;
                    if dy < 0 || dy >= frame_h as i32 {
                        continue;
                    }
                    for cx in 0..cw {
                        let dx = origin_x + cx as i32;
                        if dx < 0 || dx >= frame_w as i32 {
                            continue;
                        }
                        let sp = cy * cpitch + cx * 4;
                        if sp + 3 >= data.len() {
                            continue;
                        }
                        let a = data[sp + 3] as u32;
                        if a == 0 {
                            continue;
                        }
                        let dp = dy as usize * stride + dx as usize * 4;
                        let inv_a = 255 - a;
                        frame[dp] = ((data[sp] as u32 * a + frame[dp] as u32 * inv_a) / 255) as u8;
                        frame[dp + 1] =
                            ((data[sp + 1] as u32 * a + frame[dp + 1] as u32 * inv_a) / 255) as u8;
                        frame[dp + 2] =
                            ((data[sp + 2] as u32 * a + frame[dp + 2] as u32 * inv_a) / 255) as u8;
                        frame[dp + 3] = 255;
                    }
                }
            } else if shape_type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 as u32 {
                for cy in 0..ch {
                    let dy = origin_y + cy as i32;
                    if dy < 0 || dy >= frame_h as i32 {
                        continue;
                    }
                    for cx in 0..cw {
                        let dx = origin_x + cx as i32;
                        if dx < 0 || dx >= frame_w as i32 {
                            continue;
                        }
                        let sp = cy * cpitch + cx * 4;
                        if sp + 3 >= data.len() {
                            continue;
                        }
                        let dp = dy as usize * stride + dx as usize * 4;
                        if data[sp + 3] == 0 {
                            frame[dp] = data[sp];
                            frame[dp + 1] = data[sp + 1];
                            frame[dp + 2] = data[sp + 2];
                        } else {
                            frame[dp] ^= data[sp];
                            frame[dp + 1] ^= data[sp + 1];
                            frame[dp + 2] ^= data[sp + 2];
                        }
                        frame[dp + 3] = 255;
                    }
                }
            } else if shape_type == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32 {
                let real_h = ch / 2;
                for cy in 0..real_h {
                    let dy = origin_y + cy as i32;
                    if dy < 0 || dy >= frame_h as i32 {
                        continue;
                    }
                    for cx in 0..cw {
                        let dx = origin_x + cx as i32;
                        if dx < 0 || dx >= frame_w as i32 {
                            continue;
                        }
                        let byte_idx = cx / 8;
                        let bit = 0x80u8 >> (cx % 8);
                        let and_idx = cy * cpitch + byte_idx;
                        let xor_idx = (cy + real_h) * cpitch + byte_idx;
                        if xor_idx >= data.len() {
                            continue;
                        }
                        let and_bit = (data[and_idx] & bit) != 0;
                        let xor_bit = (data[xor_idx] & bit) != 0;
                        let dp = dy as usize * stride + dx as usize * 4;
                        match (and_bit, xor_bit) {
                            (false, false) => {
                                frame[dp] = 0;
                                frame[dp + 1] = 0;
                                frame[dp + 2] = 0;
                            }
                            (false, true) => {
                                frame[dp] = 255;
                                frame[dp + 1] = 255;
                                frame[dp + 2] = 255;
                            }
                            (true, true) => {
                                frame[dp] ^= 255;
                                frame[dp + 1] ^= 255;
                                frame[dp + 2] ^= 255;
                            }
                            (true, false) => {}
                        }
                    }
                }
            }
        }

        /// Converts the latest GPU frame from BGRA -> NV12 entirely in GPU VRAM.
        /// When `remote_cursor` is true, skips `bgra_work` copy and ALL cursor staging/Map(READ)
        /// synchronization for a 100% asynchronous GPU pipeline.
        fn convert_gpu_frame(&mut self, remote_cursor: bool) -> Result<ID3D11Texture2D> {
            let src_w = self.monitor.width;
            let src_h = self.monitor.height;
            let dst_w = self.dst_width;
            let dst_h = self.dst_height;

            let need_recreate = match &self.gpu_converter {
                Some(g) => {
                    g.src_w != src_w || g.src_h != src_h || g.dst_w != dst_w || g.dst_h != dst_h
                }
                None => true,
            };
            if need_recreate {
                self.gpu_converter = Some(GpuNv12Converter::new(
                    &self.device,
                    &self.context,
                    src_w,
                    src_h,
                    dst_w,
                    dst_h,
                )?);
            }

            let gpu = self.gpu_converter.as_mut().unwrap();
            unsafe {
                let input_view = if remote_cursor {
                    gpu.bgra_base_view.clone()
                } else {
                    self.context.CopyResource(&gpu.bgra_work, &gpu.bgra_base);

                    // Legacy fallback for older clients: composite cursor into tiny bounding box
                    if self.cursor.visible && !self.cursor.shape_data.is_empty() {
                        let cw = self.cursor.shape_info.Width as i32;
                        let raw_ch = self.cursor.shape_info.Height as i32;
                        let ch = if self.cursor.shape_info.Type
                            == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32
                        {
                            raw_ch / 2
                        } else {
                            raw_ch
                        };
                        let ox = self.cursor.x - self.cursor.shape_info.HotSpot.x;
                        let oy = self.cursor.y - self.cursor.shape_info.HotSpot.y;
                        let x0 = ox.clamp(0, src_w as i32);
                        let y0 = oy.clamp(0, src_h as i32);
                        let x1 = (ox + cw).clamp(0, src_w as i32);
                        let y1 = (oy + ch).clamp(0, src_h as i32);
                        let bw = (x1 - x0) as u32;
                        let bh = (y1 - y0) as u32;

                        if bw > 0
                            && bh > 0
                            && bw <= GpuNv12Converter::CURSOR_STAGING_SIZE
                            && bh <= GpuNv12Converter::CURSOR_STAGING_SIZE
                        {
                            let src_box = D3D11_BOX {
                                left: x0 as u32,
                                top: y0 as u32,
                                front: 0,
                                right: x1 as u32,
                                bottom: y1 as u32,
                                back: 1,
                            };
                            self.context.CopySubresourceRegion(
                                &gpu.cursor_staging,
                                0,
                                0,
                                0,
                                0,
                                &gpu.bgra_base,
                                0,
                                Some(&src_box),
                            );

                            let mut mapped = Default::default();
                            if self
                                .context
                                .Map(&gpu.cursor_staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                                .is_ok()
                            {
                                let row_bytes = (bw as usize) * 4;
                                gpu.cursor_tmp.resize(row_bytes * (bh as usize), 0);
                                let src_ptr = mapped.pData as *const u8;
                                let src_pitch = mapped.RowPitch as usize;
                                for row in 0..(bh as usize) {
                                    let s = std::slice::from_raw_parts(
                                        src_ptr.add(row * src_pitch),
                                        row_bytes,
                                    );
                                    gpu.cursor_tmp[row * row_bytes..(row + 1) * row_bytes]
                                        .copy_from_slice(s);
                                }
                                self.context.Unmap(&gpu.cursor_staging, 0);

                                // Blend cursor into the small local patch by temporarily shifting origin
                                let orig_x = self.cursor.x;
                                let orig_y = self.cursor.y;
                                let mut tmp_cursor = std::mem::take(&mut gpu.cursor_tmp);
                                self.cursor.x = orig_x - x0;
                                self.cursor.y = orig_y - y0;
                                Self::composite_cursor_into(
                                    &self.cursor,
                                    &mut tmp_cursor,
                                    bw as usize,
                                    bh as usize,
                                    row_bytes,
                                );
                                self.cursor.x = orig_x;
                                self.cursor.y = orig_y;

                                self.context.UpdateSubresource(
                                    &gpu.bgra_work,
                                    0,
                                    Some(&src_box),
                                    tmp_cursor.as_ptr() as *const _,
                                    row_bytes as u32,
                                    0,
                                );
                                gpu.cursor_tmp = tmp_cursor;
                            }
                        }
                    }

                    gpu.bgra_work_view.clone()
                };

                let idx = gpu.pool_idx;
                gpu.pool_idx = (gpu.pool_idx + 1) % gpu.nv12_pool.len();
                let (ref out_tex, ref out_view) = gpu.nv12_pool[idx];

                let mut stream = [D3D11_VIDEO_PROCESSOR_STREAM {
                    Enable: true.into(),
                    pInputSurface: std::mem::ManuallyDrop::new(Some(input_view)),
                    ..Default::default()
                }];
                let blt_res = gpu.video_context.VideoProcessorBlt(
                    &gpu.processor,
                    out_view,
                    0,
                    &stream,
                );
                let _ = std::mem::ManuallyDrop::take(&mut stream[0].pInputSurface);
                blt_res.context("VideoProcessorBlt BGRA->NV12 failed")?;
                self.context.Flush();
                Ok(out_tex.clone())
            }
        }

        /// Zero-copy GPU capture: acquires DXGI frame, separates mouse-only wakes from desktop updates,
        /// and converts BGRA -> NV12 entirely on GPU when `allow_encode` or `force_send` is set.
        pub fn capture_gpu_nv12(
            &mut self,
            timeout_ms: u32,
            allow_encode: bool,
            force_send: bool,
        ) -> Result<(Option<ID3D11Texture2D>, CursorUpdate)> {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource = None;

            let acquire_res = unsafe {
                self.duplication
                    .AcquireNextFrame(timeout_ms, &mut info, &mut resource)
            };

            match acquire_res {
                Ok(()) => {}
                Err(err) if err.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                    let cursor_upd = self.take_cursor_update();
                    if self.has_frame && (force_send || (allow_encode && self.dirty_video)) {
                        self.dirty_video = false;
                        let tex = self.convert_gpu_frame(self.remote_cursor)?;
                        return Ok((Some(tex), cursor_upd));
                    }
                    return Ok((None, cursor_upd));
                }
                Err(err) if err.code() == DXGI_ERROR_ACCESS_LOST => {
                    self.recreate_duplication()?;
                    return Ok((None, CursorUpdate::default()));
                }
                Err(err) => {
                    bail!("AcquireNextFrame failed: {err}");
                }
            }

            let update_res = (|| -> Result<()> {
                let mut cursor_changed = false;
                if info.LastMouseUpdateTime != 0 {
                    self.cursor.visible = info.PointerPosition.Visible.as_bool();
                    self.cursor.x = info.PointerPosition.Position.x;
                    self.cursor.y = info.PointerPosition.Position.y;
                    cursor_changed = true;
                }

                if info.PointerShapeBufferSize > 0 {
                    self.cursor
                        .shape_data
                        .resize(info.PointerShapeBufferSize as usize, 0);
                    let mut required = 0u32;
                    let res = unsafe {
                        self.duplication.GetFramePointerShape(
                            info.PointerShapeBufferSize,
                            self.cursor.shape_data.as_mut_ptr() as *mut _,
                            &mut required,
                            &mut self.cursor.shape_info,
                        )
                    };
                    if let Err(err) = res {
                        warn!("GetFramePointerShape failed: {err}");
                    } else {
                        self.cursor_shape_dirty = true;
                        cursor_changed = true;
                    }
                }

                let desktop_changed =
                    !self.has_frame || info.LastPresentTime != 0 || info.AccumulatedFrames > 0;
                if desktop_changed {
                    if let Some(res) = resource {
                        let src_tex: ID3D11Texture2D = res.cast().context("cast ID3D11Texture2D")?;
                        let mut desc = D3D11_TEXTURE2D_DESC::default();
                        unsafe { src_tex.GetDesc(&mut desc) };

                        if self.monitor.width != desc.Width || self.monitor.height != desc.Height {
                            self.monitor.width = desc.Width;
                            self.monitor.height = desc.Height;
                            self.dst_width = even_dim(desc.Width);
                            self.dst_height = even_dim(desc.Height);
                            if let Ok(monitors) = enumerate_monitors() {
                                if let Some(updated) = monitors
                                    .into_iter()
                                    .find(|m| m.name == self.monitor.name)
                                {
                                    self.monitor = updated;
                                }
                            }
                        }

                        let need_recreate = match &self.gpu_converter {
                            Some(g) => {
                                g.src_w != desc.Width
                                    || g.src_h != desc.Height
                                    || g.dst_w != self.dst_width
                                    || g.dst_h != self.dst_height
                            }
                            None => true,
                        };
                        if need_recreate {
                            self.gpu_converter = Some(GpuNv12Converter::new(
                                &self.device,
                                &self.context,
                                desc.Width,
                                desc.Height,
                                self.dst_width,
                                self.dst_height,
                            )?);
                        }

                        if let Some(ref gpu) = self.gpu_converter {
                            unsafe {
                                self.context.CopyResource(&gpu.bgra_base, &src_tex);
                            }
                        }
                        self.has_frame = true;
                        self.dirty_video = true;
                    }
                } else if !self.remote_cursor && cursor_changed && self.has_frame {
                    self.dirty_video = true;
                }
                Ok(())
            })();

            unsafe {
                let _ = self.duplication.ReleaseFrame();
            }

            update_res?;
            let cursor_upd = self.take_cursor_update();
            if self.has_frame && (force_send || (allow_encode && self.dirty_video)) {
                self.dirty_video = false;
                let tex = self.convert_gpu_frame(self.remote_cursor)?;
                return Ok((Some(tex), cursor_upd));
            }
            Ok((None, cursor_upd))
        }

        /// Converts `self.bgra_buffer` to NV12. When `remote_cursor` is false, composites the
        /// hardware cursor in-place by saving/restoring only the tiny cursor bounding box.
        fn convert_current_frame_to_nv12(&mut self, nv12_out: &mut Vec<u8>) {
            let w = self.monitor.width as usize;
            let h = self.monitor.height as usize;
            let stride = w * 4;

            let saved_patch = if !self.remote_cursor
                && self.cursor.visible
                && !self.cursor.shape_data.is_empty()
            {
                let cw = self.cursor.shape_info.Width as i32;
                let raw_ch = self.cursor.shape_info.Height as i32;
                let ch = if self.cursor.shape_info.Type
                    == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 as u32
                {
                    raw_ch / 2
                } else {
                    raw_ch
                };
                let ox = self.cursor.x - self.cursor.shape_info.HotSpot.x;
                let oy = self.cursor.y - self.cursor.shape_info.HotSpot.y;
                let x0 = ox.clamp(0, w as i32) as usize;
                let y0 = oy.clamp(0, h as i32) as usize;
                let x1 = (ox + cw).clamp(0, w as i32) as usize;
                let y1 = (oy + ch).clamp(0, h as i32) as usize;
                if x1 > x0 && y1 > y0 {
                    let row_bytes = (x1 - x0) * 4;
                    let mut patch = Vec::with_capacity(row_bytes * (y1 - y0));
                    for y in y0..y1 {
                        let start = y * stride + x0 * 4;
                        patch.extend_from_slice(&self.bgra_buffer[start..start + row_bytes]);
                    }
                    let mut tmp_buf = std::mem::take(&mut self.bgra_buffer);
                    self.composite_cursor(&mut tmp_buf, w, h, stride);
                    self.bgra_buffer = tmp_buf;
                    Some((x0, y0, x1, y1, patch))
                } else {
                    None
                }
            } else {
                None
            };

            bgra_to_nv12_bt709(
                &self.bgra_buffer,
                w,
                h,
                stride,
                self.dst_width as usize,
                self.dst_height as usize,
                nv12_out,
            );

            if let Some((x0, y0, x1, y1, patch)) = saved_patch {
                let row_bytes = (x1 - x0) * 4;
                for (i, y) in (y0..y1).enumerate() {
                    let start = y * stride + x0 * 4;
                    let pstart = i * row_bytes;
                    self.bgra_buffer[start..start + row_bytes]
                        .copy_from_slice(&patch[pstart..pstart + row_bytes]);
                }
            }
        }

        /// Captures the latest desktop frame into `nv12_out`.
        /// Separates mouse-only wakes from desktop updates when `remote_cursor` is true.
        pub fn capture_nv12(
            &mut self,
            timeout_ms: u32,
            allow_encode: bool,
            force_send: bool,
            nv12_out: &mut Vec<u8>,
        ) -> Result<(bool, CursorUpdate)> {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource = None;

            let acquire_res = unsafe {
                self.duplication
                    .AcquireNextFrame(timeout_ms, &mut info, &mut resource)
            };

            match acquire_res {
                Ok(()) => {}
                Err(err) if err.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                    let cursor_upd = self.take_cursor_update();
                    if self.has_frame && (force_send || (allow_encode && self.dirty_video)) {
                        self.dirty_video = false;
                        self.convert_current_frame_to_nv12(nv12_out);
                        return Ok((true, cursor_upd));
                    }
                    return Ok((false, cursor_upd));
                }
                Err(err) if err.code() == DXGI_ERROR_ACCESS_LOST => {
                    self.recreate_duplication()?;
                    return Ok((false, CursorUpdate::default()));
                }
                Err(err) => {
                    bail!("AcquireNextFrame failed: {err}");
                }
            }

            let result = (|| -> Result<()> {
                let mut cursor_changed = false;
                if info.LastMouseUpdateTime != 0 {
                    self.cursor.visible = info.PointerPosition.Visible.as_bool();
                    self.cursor.x = info.PointerPosition.Position.x;
                    self.cursor.y = info.PointerPosition.Position.y;
                    cursor_changed = true;
                }

                if info.PointerShapeBufferSize > 0 {
                    self.cursor
                        .shape_data
                        .resize(info.PointerShapeBufferSize as usize, 0);
                    let mut required = 0u32;
                    let res = unsafe {
                        self.duplication.GetFramePointerShape(
                            info.PointerShapeBufferSize,
                            self.cursor.shape_data.as_mut_ptr() as *mut _,
                            &mut required,
                            &mut self.cursor.shape_info,
                        )
                    };
                    if let Err(err) = res {
                        warn!("GetFramePointerShape failed: {err}");
                    } else {
                        self.cursor_shape_dirty = true;
                        cursor_changed = true;
                    }
                }

                let desktop_changed =
                    !self.has_frame || info.LastPresentTime != 0 || info.AccumulatedFrames > 0;
                if desktop_changed {
                    if let Some(res) = resource {
                        let src_tex: ID3D11Texture2D = res.cast().context("cast ID3D11Texture2D")?;
                        let mut desc = D3D11_TEXTURE2D_DESC::default();
                        unsafe { src_tex.GetDesc(&mut desc) };

                        let staging = self.ensure_staging(desc.Width, desc.Height)?;
                        unsafe {
                            self.context.CopyResource(&staging, &src_tex);
                            let mut mapped = Default::default();
                            self.context
                                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                                .context("Map staging texture failed")?;

                            let row_bytes = (desc.Width as usize) * 4;
                            let total_bytes = row_bytes * (desc.Height as usize);
                            if self.bgra_buffer.len() != total_bytes {
                                self.bgra_buffer.resize(total_bytes, 0);
                            }
                            let src_ptr = mapped.pData as *const u8;
                            let src_pitch = mapped.RowPitch as usize;
                            for y in 0..(desc.Height as usize) {
                                let src_row =
                                    std::slice::from_raw_parts(src_ptr.add(y * src_pitch), row_bytes);
                                self.bgra_buffer[y * row_bytes..(y + 1) * row_bytes]
                                    .copy_from_slice(src_row);
                            }
                            self.context.Unmap(&staging, 0);
                        }
                        if self.monitor.width != desc.Width || self.monitor.height != desc.Height {
                            self.monitor.width = desc.Width;
                            self.monitor.height = desc.Height;
                            self.dst_width = even_dim(desc.Width);
                            self.dst_height = even_dim(desc.Height);
                            if let Ok(monitors) = enumerate_monitors() {
                                if let Some(updated) = monitors
                                    .into_iter()
                                    .find(|m| m.name == self.monitor.name)
                                {
                                    self.monitor = updated;
                                }
                            }
                        }
                        self.has_frame = true;
                        self.dirty_video = true;
                    }
                } else if !self.remote_cursor && cursor_changed && self.has_frame {
                    self.dirty_video = true;
                }

                Ok(())
            })();

            unsafe {
                let _ = self.duplication.ReleaseFrame();
            }

            result?;
            let cursor_upd = self.take_cursor_update();
            if self.has_frame && (force_send || (allow_encode && self.dirty_video)) {
                self.dirty_video = false;
                self.convert_current_frame_to_nv12(nv12_out);
                return Ok((true, cursor_upd));
            }
            Ok((false, cursor_upd))
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{CursorUpdate, MonitorInfo};
    use anyhow::{bail, Result};

    pub fn enumerate_monitors() -> Result<Vec<MonitorInfo>> {
        bail!("DXGI monitor enumeration is only supported on Windows")
    }

    pub fn set_monitor_resolution(_device_name: &str, _width: u32, _height: u32, _fps: u32) -> bool {
        false
    }

    pub fn rescue_windows_to_primary(_virtual_rect: crate::input::MonitorRect) -> usize {
        0
    }

    pub struct DesktopCapturer;

    impl DesktopCapturer {
        pub fn new(
            _monitor: MonitorInfo,
            _req_width: u32,
            _req_height: u32,
            _remote_cursor: bool,
        ) -> Result<Self> {
            bail!("DXGI Desktop Duplication is only supported on Windows")
        }

        pub fn output_size(&self) -> (u32, u32) {
            (0, 0)
        }

        pub fn monitor(&self) -> &MonitorInfo {
            unreachable!()
        }

        pub fn has_pending_video(&self) -> bool {
            false
        }

        pub fn capture_nv12(
            &mut self,
            _timeout_ms: u32,
            _allow_encode: bool,
            _force_send: bool,
            _nv12_out: &mut Vec<u8>,
        ) -> Result<(bool, CursorUpdate)> {
            bail!("DXGI Desktop Duplication is only supported on Windows")
        }
    }
}

pub use platform::{
    enumerate_monitors, rescue_windows_to_primary, set_monitor_resolution, DesktopCapturer,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_ipad_extended_monitor_first() {
        let monitors = vec![
            MonitorInfo {
                index: 0,
                adapter_index: 0,
                output_index: 0,
                name: r"\\.\DISPLAY1".to_string(),
                left: 0,
                top: 0,
                right: 2560,
                bottom: 1440,
                width: 2560,
                height: 1440,
                is_primary: true,
            },
            MonitorInfo {
                index: 1,
                adapter_index: 0,
                output_index: 1,
                name: r"\\.\DISPLAY2".to_string(),
                left: 2560,
                top: 0,
                right: 2560 + 1920,
                bottom: 1080,
                width: 1920,
                height: 1080,
                is_primary: false,
            },
            MonitorInfo {
                index: 2,
                adapter_index: 1,
                output_index: 0,
                name: r"\\.\DISPLAY3".to_string(),
                left: 4480,
                top: 0,
                right: 4480 + 2360,
                bottom: 1640,
                width: 2360,
                height: 1640,
                is_primary: false,
            },
        ];
        assert_eq!(select_best_monitor(&monitors, None), Some(2));
        assert_eq!(select_best_monitor(&monitors, Some(1)), Some(1));
    }

    #[test]
    fn bgra_to_nv12_dimensions_and_neutral_gray() {
        // 4x4 mid-gray (128,128,128,255)
        let src = vec![128u8; 4 * 4 * 4];
        let mut out = Vec::new();
        bgra_to_nv12_bt709(&src, 4, 4, 16, 4, 4, &mut out);
        assert_eq!(out.len(), 4 * 4 + 4 * 2);
        // Chroma for neutral gray should be near 128
        for &uv in &out[16..] {
            assert!((uv as i32 - 128).abs() <= 2);
        }
    }

    #[test]
    fn converts_color_cursor_shape_with_stride() {
        // 2x2 color cursor with 12-byte pitch (4 bytes padding per row)
        let data = vec![
            1, 2, 3, 255, 4, 5, 6, 128, 0xAA, 0xAA, 0xAA, 0xAA, // row 0
            7, 8, 9, 0, 10, 11, 12, 64, 0xBB, 0xBB, 0xBB, 0xBB, // row 1
        ];
        let shape = convert_dxgi_pointer_shape(2, 2, 2, 12, 1, 0, &data).unwrap();
        assert_eq!(shape.width, 2);
        assert_eq!(shape.height, 2);
        assert_eq!(shape.hotspot_x, 1);
        assert_eq!(shape.hotspot_y, 0);
        assert_eq!(shape.format, CURSOR_FORMAT_BGRA_ALPHA);
        assert_eq!(
            shape.pixels,
            vec![
                1, 2, 3, 255, 4, 5, 6, 128, // row 0
                7, 8, 9, 0, 10, 11, 12, 64, // row 1
            ]
        );
    }

    #[test]
    fn converts_monochrome_cursor_shape() {
        // 2x1 monochrome cursor (total height = 2: row 0 = AND, row 1 = XOR)
        // Pixel 0: AND=0, XOR=0 -> opaque black
        // Pixel 1: AND=0, XOR=1 -> opaque white
        // Pixel 2: AND=1, XOR=1 -> XOR invert (alpha 128)
        // Pixel 3: AND=1, XOR=0 -> transparent (alpha 0)
        let data = vec![0b0011_0000, 0b0110_0000];
        let shape = convert_dxgi_pointer_shape(1, 4, 2, 1, 2, 0, &data).unwrap();
        assert_eq!(shape.width, 4);
        assert_eq!(shape.height, 1);
        assert_eq!(shape.format, CURSOR_FORMAT_BGRA_MASKED);
        assert_eq!(
            shape.pixels,
            vec![
                0, 0, 0, 255, // (0,0) black
                255, 255, 255, 255, // (0,1) white
                255, 255, 255, 128, // (1,1) XOR
                0, 0, 0, 0, // (1,0) transparent
            ]
        );
    }

    #[test]
    fn converts_masked_color_cursor_shape_and_rejects_bad_bounds() {
        let data = vec![
            10, 20, 30, 0, // a==0 -> opaque
            0, 0, 0, 255, // a!=0, rgb==0 -> transparent
            40, 50, 60, 255, // a!=0, rgb!=0 -> XOR
        ];
        // Truncated data (only 12 bytes for 4x1 = 16 bytes) must return None
        assert!(convert_dxgi_pointer_shape(4, 4, 1, 16, 0, 0, &data).is_none());

        let mut full = data;
        full.extend_from_slice(&[0, 0, 0, 0]); // pixel 3: a==0 -> opaque black
        let shape = convert_dxgi_pointer_shape(4, 4, 1, 16, 0, 0, &full).unwrap();
        assert_eq!(shape.format, CURSOR_FORMAT_BGRA_MASKED);
        assert_eq!(
            shape.pixels,
            vec![
                10, 20, 30, 255, // opaque
                0, 0, 0, 0, // transparent
                40, 50, 60, 128, // XOR
                0, 0, 0, 255, // opaque black
            ]
        );

        // Oversized cursor rejected
        assert!(convert_dxgi_pointer_shape(2, MAX_CURSOR_DIM as u32 + 1, 1, 1200, 0, 0, &full).is_none());
        // Unknown shape type rejected
        assert!(convert_dxgi_pointer_shape(99, 1, 1, 4, 0, 0, &full).is_none());
    }
}
