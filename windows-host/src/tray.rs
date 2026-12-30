//! Native Windows 11 system tray (notification area) icon and context menu for Annex Display Host.

#[cfg(windows)]
mod platform {
    use crate::i18n::{self, Language};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject, HBITMAP};
    use windows::Win32::System::Console::GetConsoleWindow;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::Shell::{
        ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
        NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
        PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow, ShowWindow,
        TrackPopupMenu, TranslateMessage, HICON, ICONINFO, MF_CHECKED, MF_GRAYED, MF_POPUP,
        MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SW_HIDE, SW_SHOWNORMAL, TPM_BOTTOMALIGN,
        TPM_LEFTALIGN, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
        WM_USER, WNDCLASSW,
    };

    const WM_TRAYICON: u32 = WM_USER + 1;
    const WM_UPDATE_STATUS: u32 = WM_USER + 2;
    const ID_OPEN_LOG: usize = 1001;
    const ID_DISPLAY_SETTINGS: usize = 1002;
    const ID_EXIT: usize = 1003;
    const ID_RESCUE_WINDOWS: usize = 1004;
    const ID_TOGGLE_WIFI: usize = 1010;
    const ID_COPY_PIN: usize = 1011;
    const ID_REGEN_PIN: usize = 1012;
    const ID_LANG_EN: usize = 1020;
    const ID_LANG_JA: usize = 1021;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum TrayStatus {
        Idle,
        Connected(String),
    }

    struct TrayState {
        shutdown: Arc<AtomicBool>,
        log_path: PathBuf,
        wifi: Arc<crate::wifi::WifiController>,
        status: Mutex<TrayStatus>,
        hwnd: Mutex<isize>,
    }

    static TRAY_STATE: OnceLock<Arc<TrayState>> = OnceLock::new();

    fn format_status(
        status: &TrayStatus,
        wifi: &crate::wifi::WifiController,
        lang: Language,
    ) -> String {
        match status {
            TrayStatus::Idle => {
                if let Some(pin) = wifi.current_pin() {
                    i18n::status_idle_wifi(lang, &pin)
                } else {
                    i18n::status_idle_usb(lang)
                }
            }
            TrayStatus::Connected(transport) => i18n::status_connected(lang, transport),
        }
    }

    pub fn hide_console_window() {
        unsafe {
            let hwnd = GetConsoleWindow();
            if !hwnd.0.is_null() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn refresh_status() {
        if let Some(state) = TRAY_STATE.get() {
            if let Ok(raw_hwnd) = state.hwnd.lock() {
                if *raw_hwnd != 0 {
                    unsafe {
                        let _ = PostMessageW(
                            HWND(*raw_hwnd as *mut _),
                            WM_UPDATE_STATUS,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
        }
    }

    pub fn set_idle() {
        if let Some(state) = TRAY_STATE.get() {
            if let Ok(mut s) = state.status.lock() {
                *s = TrayStatus::Idle;
            }
            refresh_status();
        }
    }

    pub fn set_connected(transport: &str) {
        if let Some(state) = TRAY_STATE.get() {
            if let Ok(mut s) = state.status.lock() {
                *s = TrayStatus::Connected(transport.to_string());
            }
            refresh_status();
        }
    }

    pub fn shutdown_tray() {
        if let Some(state) = TRAY_STATE.get() {
            if let Ok(raw_hwnd) = state.hwnd.lock() {
                if *raw_hwnd != 0 {
                    unsafe {
                        let _ = PostMessageW(
                            HWND(*raw_hwnd as *mut _),
                            WM_CLOSE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
        }
    }

    pub fn spawn_tray(
        shutdown: Arc<AtomicBool>,
        log_path: PathBuf,
        wifi: Arc<crate::wifi::WifiController>,
    ) -> thread::JoinHandle<()> {
        let state = Arc::new(TrayState {
            shutdown,
            log_path,
            wifi,
            status: Mutex::new(TrayStatus::Idle),
            hwnd: Mutex::new(0),
        });
        let _ = TRAY_STATE.set(Arc::clone(&state));

        thread::Builder::new()
            .name("annex-tray".to_string())
            .spawn(move || unsafe {
                run_tray_loop(state);
            })
            .expect("failed to spawn tray thread")
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn set_tip(nid: &mut NOTIFYICONDATAW, text: &str) {
        nid.szTip.fill(0);
        for (i, ch) in text.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = ch;
        }
    }

    /// Signed distance to an axis-aligned rounded box centered at `(cx, cy)` with half-extents `(hx, hy)` and corner radius `r`.
    fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
        let qx = (px - cx).abs() - (hx - r);
        let qy = (py - cy).abs() - (hy - r);
        let out_x = qx.max(0.0);
        let out_y = qy.max(0.0);
        (out_x * out_x + out_y * out_y).sqrt() + qx.max(qy).min(0.0) - r
    }

    fn blend_over(dst: [f32; 4], src: [f32; 4]) -> [f32; 4] {
        let sa = src[3];
        let da = dst[3];
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 1e-6 {
            return [0.0; 4];
        }
        [
            (src[0] * sa + dst[0] * da * (1.0 - sa)) / out_a,
            (src[1] * sa + dst[1] * da * (1.0 - sa)) / out_a,
            (src[2] * sa + dst[2] * da * (1.0 - sa)) / out_a,
            out_a,
        ]
    }

    /// Generates a modern 32x32 4x4-supersampled anti-aliased dual-display icon
    /// (overlapping dark glass main screen + vibrant cyan-to-indigo iPad screen with subtle glow).
    unsafe fn create_monitor_icon() -> Option<HICON> {
        const SIZE: usize = 32;
        const SS: usize = 4;
        let mut pixels = vec![0u8; SIZE * SIZE * 4]; // BGRA (top-down)

        for y in 0..SIZE {
            for x in 0..SIZE {
                let mut acc = [0.0f32; 4]; // RGBA

                for sy in 0..SS {
                    for sx in 0..SS {
                        let px = x as f32 + (sx as f32 + 0.5) / SS as f32;
                        let py = y as f32 + (sy as f32 + 0.5) / SS as f32;

                        let mut col = [0.0f32; 4];

                        // 1. Back display (Windows screen, top-left): sleek slate-indigo rounded card
                        let d_back = sd_rounded_box(px, py, 12.2, 12.0, 9.8, 7.6, 2.8);
                        if d_back < 0.0 {
                            let t = ((px - 2.4) / 19.6).clamp(0.0, 1.0);
                            let mut r = 34.0 + 22.0 * t;
                            let mut g = 42.0 + 28.0 * t;
                            let mut b = 68.0 + 48.0 * t;
                            // Crisp 1.1px light rim
                            if d_back > -1.15 {
                                r = 135.0;
                                g = 175.0;
                                b = 235.0;
                            }
                            col = blend_over(col, [r / 255.0, g / 255.0, b / 255.0, 0.96]);
                        }

                        // 2. Soft drop shadow behind front display
                        let d_shadow = sd_rounded_box(px, py, 19.2, 19.8, 10.6, 8.2, 3.2);
                        if d_shadow < 1.8 {
                            let sa = ((1.8 - d_shadow) / 3.4).clamp(0.0, 1.0) * 0.42;
                            col = blend_over(col, [0.02, 0.04, 0.10, sa]);
                        }

                        // 3. Front display (iPad Air screen, bottom-right): electric cyan -> azure -> indigo gradient
                        let d_front = sd_rounded_box(px, py, 19.4, 19.2, 10.4, 8.0, 3.0);
                        if d_front < 0.0 {
                            let u = ((px - 9.0) / 20.8).clamp(0.0, 1.0);
                            let v = ((py - 11.2) / 16.0).clamp(0.0, 1.0);
                            let diag = (0.65 * u + 0.35 * v).clamp(0.0, 1.0);

                            // Vibrant Fluent / macOS gradient: cyan (#22D3EE) -> blue (#3B82F6) -> indigo (#6366F1)
                            let mut r = 34.0 + 68.0 * diag;
                            let mut g = 211.0 - 112.0 * diag;
                            let mut b = 238.0 + 10.0 * (1.0 - (diag - 0.5).abs() * 2.0);

                            // Subtle top-left glass specular sheen
                            let sheen = (1.0 - (v * 1.9)).clamp(0.0, 1.0) * 0.22;
                            r += (255.0 - r) * sheen;
                            g += (255.0 - g) * sheen;
                            b += (255.0 - b) * sheen;

                            // Crisp 1.0px translucent white inner bezel
                            if d_front > -1.05 {
                                r = r * 0.35 + 255.0 * 0.65;
                                g = g * 0.35 + 255.0 * 0.65;
                                b = b * 0.35 + 255.0 * 0.65;
                            }

                            // Minimalist iPad home indicator pill at bottom center
                            let d_pill = sd_rounded_box(px, py, 19.4, 24.8, 3.4, 0.65, 0.65);
                            if d_pill < 0.0 {
                                r = r * 0.2 + 255.0 * 0.8;
                                g = g * 0.2 + 255.0 * 0.8;
                                b = b * 0.2 + 255.0 * 0.8;
                            }

                            col = blend_over(col, [r / 255.0, g / 255.0, b / 255.0, 1.0]);
                        }

                        // Premultiply for proper supersample averaging
                        acc[0] += col[0] * col[3];
                        acc[1] += col[1] * col[3];
                        acc[2] += col[2] * col[3];
                        acc[3] += col[3];
                    }
                }

                let inv = 1.0 / (SS * SS) as f32;
                let a = (acc[3] * inv).clamp(0.0, 1.0);
                let idx = (y * SIZE + x) * 4;
                if a > 1e-4 {
                    let r = ((acc[0] * inv) / a).clamp(0.0, 1.0);
                    let g = ((acc[1] * inv) / a).clamp(0.0, 1.0);
                    let b = ((acc[2] * inv) / a).clamp(0.0, 1.0);
                    pixels[idx] = (b * 255.0).round() as u8;
                    pixels[idx + 1] = (g * 255.0).round() as u8;
                    pixels[idx + 2] = (r * 255.0).round() as u8;
                    pixels[idx + 3] = (a * 255.0).round() as u8;
                }
            }
        }

        let color_bmp: HBITMAP = CreateBitmap(
            SIZE as i32,
            SIZE as i32,
            1,
            32,
            Some(pixels.as_ptr() as *const _),
        );
        let mask_bits = vec![0u8; (SIZE * SIZE) / 8];
        let mask_bmp: HBITMAP = CreateBitmap(
            SIZE as i32,
            SIZE as i32,
            1,
            1,
            Some(mask_bits.as_ptr() as *const _),
        );

        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(color_bmp);
        let _ = DeleteObject(mask_bmp);
        icon
    }

    /// Enables Windows 11 native Dark/Light theme styling (rounded Fluent popup menus)
    /// via uxtheme.dll ordinals 135 (`SetPreferredAppMode`) and 136 (`FlushMenuThemes`).
    unsafe fn enable_windows_dark_mode_menus() {
        if let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) {
            // Ordinal 135: SetPreferredAppMode(AllowDark = 1)
            if let Some(proc) = GetProcAddress(uxtheme, windows::core::PCSTR(135usize as *const u8)) {
                let set_preferred_app_mode: extern "system" fn(i32) -> i32 =
                    std::mem::transmute(proc);
                set_preferred_app_mode(1); // AllowDark: automatically follows Windows Light/Dark theme
            }
            // Ordinal 136: FlushMenuThemes()
            if let Some(proc) = GetProcAddress(uxtheme, windows::core::PCSTR(136usize as *const u8)) {
                let flush_menu_themes: extern "system" fn() = std::mem::transmute(proc);
                flush_menu_themes();
            }
        }
    }

    unsafe fn run_tray_loop(state: Arc<TrayState>) {
        enable_windows_dark_mode_menus();
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("AnnexDisplayHostTrayClass");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(tray_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = match CreateWindowExW(
            Default::default(),
            class_name,
            w!("Annex Display Host"),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        ) {
            Ok(h) => h,
            Err(_) => return,
        };

        if let Ok(mut guard) = state.hwnd.lock() {
            *guard = hwnd.0 as isize;
        }

        let icon = create_monitor_icon().unwrap_or_default();
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAYICON,
            hIcon: icon,
            ..Default::default()
        };
        let initial_tip = format_status(&TrayStatus::Idle, &state.wifi, i18n::current_language());
        set_tip(&mut nid, &initial_tip);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_UPDATE_STATUS {
                let status = state
                    .status
                    .lock()
                    .ok()
                    .map(|s| s.clone())
                    .unwrap_or(TrayStatus::Idle);
                let tip = format_status(&status, &state.wifi, i18n::current_language());
                set_tip(&mut nid, &tip);
                nid.uFlags = NIF_TIP;
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        if !icon.0.is_null() {
            let _ = DestroyIcon(icon);
        }
        if let Ok(mut guard) = state.hwnd.lock() {
            *guard = 0;
        }
    }

    unsafe fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> bool {
        #[link(name = "user32")]
        extern "system" {
            fn OpenClipboard(h_wnd_new_owner: *mut std::ffi::c_void) -> i32;
            fn EmptyClipboard() -> i32;
            fn SetClipboardData(
                u_format: u32,
                h_mem: *mut std::ffi::c_void,
            ) -> *mut std::ffi::c_void;
            fn CloseClipboard() -> i32;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut std::ffi::c_void;
            fn GlobalLock(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
            fn GlobalUnlock(h_mem: *mut std::ffi::c_void) -> i32;
            fn GlobalFree(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
        }

        const CF_UNICODETEXT: u32 = 13;
        const GMEM_MOVEABLE: u32 = 0x0002;

        let wide = to_wide(text);
        let byte_len = wide.len() * std::mem::size_of::<u16>();

        if OpenClipboard(hwnd.0) == 0 {
            return false;
        }

        let mut ok = false;
        if EmptyClipboard() != 0 {
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if !hmem.is_null() {
                let ptr = GlobalLock(hmem) as *mut u16;
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                    GlobalUnlock(hmem);
                    if !SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                        ok = true;
                    } else {
                        GlobalFree(hmem);
                    }
                } else {
                    GlobalFree(hmem);
                }
            }
        }
        CloseClipboard();
        ok
    }

    unsafe fn show_context_menu(hwnd: HWND) {
        enable_windows_dark_mode_menus();
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };

        let lang = i18n::current_language();
        let (status, wifi_on, wifi_pin) = match TRAY_STATE.get() {
            Some(s) => {
                let current_status = s
                    .status
                    .lock()
                    .ok()
                    .map(|t| t.clone())
                    .unwrap_or(TrayStatus::Idle);
                (
                    format_status(&current_status, &s.wifi, lang),
                    s.wifi.is_enabled(),
                    s.wifi.current_pin(),
                )
            }
            None => ("Annex Display Host".to_string(), false, None),
        };

        let status_w = to_wide(&status);
        let toggle_wifi_w = to_wide(i18n::menu_toggle_wifi(lang));
        let rescue_w = to_wide(i18n::menu_rescue_windows(lang));
        let log_w = to_wide(i18n::menu_open_log(lang));
        let disp_w = to_wide(i18n::menu_display_settings(lang));
        let lang_w = to_wide(i18n::menu_language());
        let lang_en_w = to_wide(i18n::menu_lang_en());
        let lang_ja_w = to_wide(i18n::menu_lang_ja());
        let exit_w = to_wide(i18n::menu_exit(lang));

        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(status_w.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        let wifi_flags = MF_STRING | if wifi_on { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(
            menu,
            wifi_flags,
            ID_TOGGLE_WIFI,
            PCWSTR(toggle_wifi_w.as_ptr()),
        );
        if wifi_on {
            if let Some(pin) = wifi_pin {
                let copy_w = to_wide(&i18n::menu_copy_pin(lang, &pin));
                let regen_w = to_wide(i18n::menu_regen_pin(lang));
                let _ = AppendMenuW(menu, MF_STRING, ID_COPY_PIN, PCWSTR(copy_w.as_ptr()));
                let _ = AppendMenuW(menu, MF_STRING, ID_REGEN_PIN, PCWSTR(regen_w.as_ptr()));
            }
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            ID_RESCUE_WINDOWS,
            PCWSTR(rescue_w.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_STRING, ID_OPEN_LOG, PCWSTR(log_w.as_ptr()));
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            ID_DISPLAY_SETTINGS,
            PCWSTR(disp_w.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        if let Ok(lang_menu) = CreatePopupMenu() {
            let en_flags = MF_STRING | if lang == Language::En { MF_CHECKED } else { MF_UNCHECKED };
            let ja_flags = MF_STRING | if lang == Language::Ja { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(lang_menu, en_flags, ID_LANG_EN, PCWSTR(lang_en_w.as_ptr()));
            let _ = AppendMenuW(lang_menu, ja_flags, ID_LANG_JA, PCWSTR(lang_ja_w.as_ptr()));
            let _ = AppendMenuW(
                menu,
                MF_POPUP,
                lang_menu.0 as usize,
                PCWSTR(lang_w.as_ptr()),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        }
        let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, PCWSTR(exit_w.as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }

    unsafe fn shell_open(target: &str) {
        let verb = w!("open");
        let file = to_wide(target);
        ShellExecuteW(
            None,
            verb,
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TRAYICON => {
                let event = (lparam.0 & 0xFFFF) as u32;
                if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                    show_context_menu(hwnd);
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let cmd_id = wparam.0 & 0xFFFF;
                match cmd_id {
                    ID_TOGGLE_WIFI => {
                        if let Some(state) = TRAY_STATE.get() {
                            match state.wifi.toggle() {
                                Ok(_) => refresh_status(),
                                Err(err) => {
                                    tracing::warn!("failed to toggle Wi-Fi mode: {err:#}");
                                }
                            }
                        }
                    }
                    ID_COPY_PIN => {
                        if let Some(pin) = TRAY_STATE.get().and_then(|s| s.wifi.current_pin()) {
                            if copy_text_to_clipboard(hwnd, &pin) {
                                tracing::info!("copied Wi-Fi PIN to clipboard");
                            } else {
                                tracing::warn!("failed to copy Wi-Fi PIN to clipboard");
                            }
                        }
                    }
                    ID_REGEN_PIN => {
                        if let Some(state) = TRAY_STATE.get() {
                            match state.wifi.regenerate_pin() {
                                Ok(Some(_)) => refresh_status(),
                                Ok(None) => {}
                                Err(err) => {
                                    tracing::warn!("failed to regenerate Wi-Fi PIN: {err:#}");
                                }
                            }
                        }
                    }
                    ID_LANG_EN | ID_LANG_JA => {
                        let new_lang = if cmd_id == ID_LANG_JA {
                            Language::Ja
                        } else {
                            Language::En
                        };
                        i18n::set_language(new_lang);
                        if let Err(err) = i18n::save_language(new_lang) {
                            tracing::warn!("failed to persist language preference: {err}");
                        }
                        tracing::info!("UI language switched to {}", new_lang.code());
                        refresh_status();
                    }
                    ID_RESCUE_WINDOWS => {
                        if let Ok(monitors) = crate::capture::enumerate_monitors() {
                            for m in monitors.into_iter().filter(|m| !m.is_primary) {
                                crate::capture::rescue_windows_to_primary(m.rect());
                            }
                        }
                    }
                    ID_OPEN_LOG => {
                        if let Some(state) = TRAY_STATE.get() {
                            shell_open(&state.log_path.to_string_lossy());
                        }
                    }
                    ID_DISPLAY_SETTINGS => {
                        shell_open("ms-settings:display");
                    }
                    ID_EXIT => {
                        if let Some(state) = TRAY_STATE.get() {
                            state.shutdown.store(true, Ordering::Release);
                        }
                        let _ = DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::thread;

    pub fn hide_console_window() {}
    pub fn set_idle() {}
    pub fn set_connected(_transport: &str) {}
    pub fn shutdown_tray() {}
    pub fn spawn_tray(
        _shutdown: Arc<AtomicBool>,
        _log_path: PathBuf,
        _wifi: Arc<crate::wifi::WifiController>,
    ) -> thread::JoinHandle<()> {
        thread::spawn(|| {})
    }
}

pub use platform::{hide_console_window, set_connected, set_idle, shutdown_tray, spawn_tray};
