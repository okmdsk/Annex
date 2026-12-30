//! DXGI Desktop Duplication capture, hardware cursor compositing, and BT.709 BGRA -> NV12 conversion.

use crate::input::MonitorRect;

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
/// Resizes with nearest-neighbor sampling if `(src_w, src_h) != (dst_w, dst_h)`.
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

    for y in 0..dst_h {
        let sy = if same_size { y } else { (y * src_h) / dst_h };
        let src_row = sy * src_stride;
        let y_row = y * dst_w;

        if y % 2 == 0 {
            let uv_row = (y / 2) * dst_w;
            for x in 0..dst_w {
                let sx = if same_size { x } else { (x * src_w) / dst_w };
                let p = src_row + sx * 4;
                let b = src[p] as i32;
                let g = src[p + 1] as i32;
                let r = src[p + 2] as i32;

                // BT.709 limited range (16..235 for Y, 16..240 for Cb/Cr)
                let y_val = ((47 * r + 157 * g + 16 * b + 128) >> 8) + 16;
                y_plane[y_row + x] = y_val.clamp(16, 235) as u8;

                if x % 2 == 0 {
                    let u_val = ((-26 * r - 87 * g + 112 * b + 128) >> 8) + 128;
                    let v_val = ((112 * r - 102 * g - 10 * b + 128) >> 8) + 128;
                    uv_plane[uv_row + x] = u_val.clamp(16, 240) as u8;
                    uv_plane[uv_row + x + 1] = v_val.clamp(16, 240) as u8;
                }
            }
        } else {
            for x in 0..dst_w {
                let sx = if same_size { x } else { (x * src_w) / dst_w };
                let p = src_row + sx * 4;
                let b = src[p] as i32;
                let g = src[p + 1] as i32;
                let r = src[p + 2] as i32;

                let y_val = ((47 * r + 157 * g + 16 * b + 128) >> 8) + 16;
                y_plane[y_row + x] = y_val.clamp(16, 235) as u8;
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::{bgra_to_nv12_bt709, even_dim, MonitorInfo};
    use anyhow::{bail, Context, Result};
    use tracing::{info, warn};
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::Foundation::{BOOL, HMODULE, HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_SDK_VERSION,
        D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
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

    pub struct DesktopCapturer {
        monitor: MonitorInfo,
        dst_width: u32,
        dst_height: u32,
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        duplication: IDXGIOutputDuplication,
        staging: Option<ID3D11Texture2D>,
        bgra_buffer: Vec<u8>,
        has_frame: bool,
        cursor: CursorState,
    }

    impl DesktopCapturer {
        pub fn new(monitor: MonitorInfo, req_width: u32, req_height: u32) -> Result<Self> {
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
                bgra_buffer: Vec::new(),
                has_frame: false,
                cursor: CursorState::default(),
            })
        }

        pub fn output_size(&self) -> (u32, u32) {
            (self.dst_width, self.dst_height)
        }

        pub fn monitor(&self) -> &MonitorInfo {
            &self.monitor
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

                let device = device.context("D3D11 device was null")?;
                let context = context.context("D3D11 context was null")?;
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
            self.has_frame = false;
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
            if !self.cursor.visible || self.cursor.shape_data.is_empty() {
                return;
            }
            let cw = self.cursor.shape_info.Width as usize;
            let ch = self.cursor.shape_info.Height as usize;
            let cpitch = self.cursor.shape_info.Pitch as usize;
            let hotspot_x = self.cursor.shape_info.HotSpot.x;
            let hotspot_y = self.cursor.shape_info.HotSpot.y;
            let origin_x = self.cursor.x - hotspot_x;
            let origin_y = self.cursor.y - hotspot_y;
            let shape_type = self.cursor.shape_info.Type;
            let data = &self.cursor.shape_data;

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

        /// Captures the latest desktop frame into `nv12_out`.
        /// Returns `Ok(true)` if `nv12_out` contains a valid frame (new or cached), or `Ok(false)` if no frame has ever arrived yet.
        pub fn capture_nv12(&mut self, timeout_ms: u32, nv12_out: &mut Vec<u8>) -> Result<bool> {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource = None;

            let acquire_res = unsafe {
                self.duplication
                    .AcquireNextFrame(timeout_ms, &mut info, &mut resource)
            };

            match acquire_res {
                Ok(()) => {}
                Err(err) if err.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                    if !self.has_frame {
                        return Ok(false);
                    }
                    // Re-encode cached frame with current cursor overlay only when caller requests it.
                    let mut composited = self.bgra_buffer.clone();
                    let w = self.monitor.width as usize;
                    let h = self.monitor.height as usize;
                    self.composite_cursor(&mut composited, w, h, w * 4);
                    bgra_to_nv12_bt709(
                        &composited,
                        w,
                        h,
                        w * 4,
                        self.dst_width as usize,
                        self.dst_height as usize,
                        nv12_out,
                    );
                    return Ok(true);
                }
                Err(err) if err.code() == DXGI_ERROR_ACCESS_LOST => {
                    self.recreate_duplication()?;
                    return Ok(false);
                }
                Err(err) => {
                    bail!("AcquireNextFrame failed: {err}");
                }
            }

            let result = (|| -> Result<bool> {
                if info.LastMouseUpdateTime != 0 {
                    self.cursor.visible = info.PointerPosition.Visible.as_bool();
                    self.cursor.x = info.PointerPosition.Position.x;
                    self.cursor.y = info.PointerPosition.Position.y;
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
                    }
                }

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
                            let src_row = std::slice::from_raw_parts(src_ptr.add(y * src_pitch), row_bytes);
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
                }

                if !self.has_frame {
                    return Ok(false);
                }

                let w = self.monitor.width as usize;
                let h = self.monitor.height as usize;
                let mut composited = self.bgra_buffer.clone();
                self.composite_cursor(&mut composited, w, h, w * 4);
                bgra_to_nv12_bt709(
                    &composited,
                    w,
                    h,
                    w * 4,
                    self.dst_width as usize,
                    self.dst_height as usize,
                    nv12_out,
                );
                Ok(true)
            })();

            unsafe {
                let _ = self.duplication.ReleaseFrame();
            }

            result
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::MonitorInfo;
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
        pub fn new(_monitor: MonitorInfo, _req_width: u32, _req_height: u32) -> Result<Self> {
            bail!("DXGI Desktop Duplication is only supported on Windows")
        }

        pub fn output_size(&self) -> (u32, u32) {
            (0, 0)
        }

        pub fn monitor(&self) -> &MonitorInfo {
            unreachable!()
        }

        pub fn capture_nv12(&mut self, _timeout_ms: u32, _nv12_out: &mut Vec<u8>) -> Result<bool> {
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
}
