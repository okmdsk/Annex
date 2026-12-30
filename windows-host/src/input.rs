//! Multi-monitor aware remote mouse/touch/scroll injector using `SendInput`.

#[derive(Debug, Clone, Copy)]
pub struct MonitorRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MonitorRect {
    pub fn width(&self) -> i32 {
        (self.right - self.left).max(1)
    }

    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(1)
    }
}

#[cfg(windows)]
mod platform {
    use super::MonitorRect;
    use crate::protocol::{InputEventKind, InputEventPayload};
    use anyhow::Result;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
        MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
        MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
        MOUSEEVENTF_WHEEL, MOUSE_EVENT_FLAGS, MOUSEINPUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    pub struct InputInjector {
        rect: MonitorRect,
    }

    impl InputInjector {
        pub fn new(rect: MonitorRect) -> Self {
            Self { rect }
        }

        pub fn update_rect(&mut self, rect: MonitorRect) {
            self.rect = rect;
        }

        /// Maps normalized `(0..=65535, 0..=65535)` coordinates inside `self.rect`
        /// to `SendInput` `MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK` coordinates.
        fn to_virtual_desktop_abs(&self, nx: u16, ny: u16) -> (i32, i32) {
            let mon_w = self.rect.width().max(1) as f64;
            let mon_h = self.rect.height().max(1) as f64;

            let px = self.rect.left as f64 + (nx as f64 / 65535.0) * (mon_w - 1.0);
            let py = self.rect.top as f64 + (ny as f64 / 65535.0) * (mon_h - 1.0);

            unsafe {
                let vx = GetSystemMetrics(SM_XVIRTUALSCREEN) as f64;
                let vy = GetSystemMetrics(SM_YVIRTUALSCREEN) as f64;
                let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as f64;
                let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as f64;

                let abs_x = (((px - vx) * 65535.0) / (vw - 1.0).max(1.0)).round() as i32;
                let abs_y = (((py - vy) * 65535.0) / (vh - 1.0).max(1.0)).round() as i32;
                (abs_x.clamp(0, 65535), abs_y.clamp(0, 65535))
            }
        }

        fn send_mouse(dx: i32, dy: i32, mouse_data: i32, flags: MOUSE_EVENT_FLAGS) {
            let mi = MOUSEINPUT {
                dx,
                dy,
                mouseData: mouse_data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            };
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 { mi },
            };
            unsafe {
                SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
            }
        }

        pub fn inject(&self, ev: InputEventPayload) -> Result<()> {
            let (ax, ay) = self.to_virtual_desktop_abs(ev.x, ev.y);
            let abs_flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;

            match ev.kind {
                InputEventKind::Move => {
                    Self::send_mouse(ax, ay, 0, abs_flags);
                }
                InputEventKind::Down => {
                    Self::send_mouse(ax, ay, 0, abs_flags);
                    let btn = match ev.arg1 {
                        1 => MOUSEEVENTF_RIGHTDOWN,
                        2 => MOUSEEVENTF_MIDDLEDOWN,
                        _ => MOUSEEVENTF_LEFTDOWN,
                    };
                    Self::send_mouse(0, 0, 0, btn);
                }
                InputEventKind::Up => {
                    Self::send_mouse(ax, ay, 0, abs_flags);
                    let btn = match ev.arg1 {
                        1 => MOUSEEVENTF_RIGHTUP,
                        2 => MOUSEEVENTF_MIDDLEUP,
                        _ => MOUSEEVENTF_LEFTUP,
                    };
                    Self::send_mouse(0, 0, 0, btn);
                }
                InputEventKind::Scroll => {
                    Self::send_mouse(ax, ay, 0, abs_flags);
                    if ev.arg2 != 0 {
                        Self::send_mouse(0, 0, ev.arg2 as i32, MOUSEEVENTF_WHEEL);
                    }
                    if ev.arg1 != 0 {
                        Self::send_mouse(0, 0, ev.arg1 as i32, MOUSEEVENTF_HWHEEL);
                    }
                }
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::MonitorRect;
    use crate::protocol::InputEventPayload;
    use anyhow::Result;

    pub struct InputInjector;

    impl InputInjector {
        pub fn new(_rect: MonitorRect) -> Self {
            Self
        }

        pub fn update_rect(&mut self, _rect: MonitorRect) {}

        pub fn inject(&self, _ev: InputEventPayload) -> Result<()> {
            Ok(())
        }
    }
}

pub use platform::InputInjector;
