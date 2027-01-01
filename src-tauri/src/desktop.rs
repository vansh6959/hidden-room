//! Everything that talks to Windows itself: noticing the knock, the curtain,
//! and making a second start of the app reach the first one.
//!
//! The knock is noticed by looking at one key (Ctrl) and the mouse position a
//! few dozen times a second. No keyboard hook is used, so other keys are never
//! seen by this app.

use crate::entrance::Point;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use windows::core::{w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const MAX_POINTS: usize = 5_000;
const CURTAIN: Duration = Duration::from_millis(650);

// ---------- One app per vault ----------

/// A signal shared by every copy of the app that uses the same vault.
pub struct Doorbell(isize);

impl Doorbell {
    /// Gives none if the app was already running. That one has then been asked
    /// to show itself if `ring` is set, and this one should stop.
    pub fn install(vault: &Path, ring: bool) -> windows::core::Result<Option<Doorbell>> {
        let path = vault.to_string_lossy().to_lowercase();
        let id: String = Sha256::digest(path.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        unsafe {
            let event = CreateEventW(None, false, false, &HSTRING::from(format!("Local\\hidden-room-{id}")))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if ring {
                    // Lets the running app come to the front
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    SetEvent(event)?;
                }
                return Ok(None);
            }
            Ok(Some(Doorbell(event.0 as isize)))
        }
    }

    /// Waits a moment. True if the app was started again meanwhile.
    fn rang(&self, wait: u32) -> bool {
        unsafe { WaitForSingleObject(HANDLE(self.0 as *mut _), wait) == WAIT_OBJECT_0 }
    }
}

// ---------- The knock ----------

fn is_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}

fn mouse() -> Option<POINT> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok().map(|_| point)
}

/// Never returns. Reports each shape drawn with Ctrl held, over any app.
/// A click or Alt means the Ctrl was for that app, so the drawing is dropped.
pub fn watch(
    bell: Doorbell,
    started_again: impl Fn(),
    drawn: impl Fn(&[Point]),
) -> ! {
    let mut was_down = true;
    let mut drawing: Option<Vec<Point>> = None;
    loop {
        if bell.rang(if drawing.is_some() { 8 } else { 30 }) {
            started_again();
        }
        let down = is_down(VK_CONTROL);
        if down && !was_down {
            drawing = Some(vec![]);
        }
        if let Some(line) = &mut drawing {
            let clicking = is_down(VK_LBUTTON) || is_down(VK_RBUTTON) || is_down(VK_MENU);
            match mouse() {
                _ if !down => {
                    let line = drawing.take().unwrap_or_default();
                    drawn(&line);
                }
                Some(p) if !clicking && line.len() < MAX_POINTS => {
                    let p = (p.x as f64, p.y as f64);
                    if line.last() != Some(&p) {
                        line.push(p);
                    }
                }
                _ => drawing = None,
            }
        }
        was_down = down;
    }
}

// ---------- Hiding ----------

/// Closes file pickers and other small windows that belong to ours. Hiding the
/// main window alone would leave them on the screen.
pub fn close_dialogs(main: HWND) {
    unsafe extern "system" fn each(window: HWND, main: LPARAM) -> BOOL {
        unsafe {
            let main = HWND(main.0 as *mut _);
            if window != main && IsWindowVisible(window).as_bool() && GetAncestor(window, GA_ROOTOWNER) == main {
                let _ = ShowWindowAsync(window, SW_HIDE);
                let _ = PostMessageW(Some(window), WM_COMMAND, WPARAM(IDCANCEL.0 as usize), LPARAM(0));
                let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        true.into()
    }
    let _ = unsafe { EnumWindows(Some(each), LPARAM(main.0 as isize)) };
}

// ---------- The curtain ----------

/// The whole monitor that has the mouse.
fn monitor() -> Option<RECT> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let monitor = MonitorFromPoint(mouse()?, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).as_bool().then_some(info.rcMonitor)
    }
}

fn wants_animations() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    on.as_bool()
}

/// A picture of the screen, kept in memory and shown as two halves on top.
struct Curtain {
    area: RECT,
    picture: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    halves: Vec<HWND>,
}

impl Curtain {
    fn hang(area: RECT) -> windows::core::Result<Curtain> {
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        unsafe {
            let screen = GetDC(None);
            let picture = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let before = SelectObject(picture, bitmap.into());
            let copied = BitBlt(picture, 0, 0, width, height, Some(screen), area.left, area.top, SRCCOPY);
            ReleaseDC(None, screen);
            // From here Drop cleans up, whatever goes wrong
            let mut curtain = Curtain { area, picture, bitmap, before, halves: vec![] };
            copied?;
            for _ in 0..2 {
                curtain.halves.push(CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                    w!("STATIC"),
                    PCWSTR::null(),
                    WS_POPUP,
                    0, 0, 1, 1,
                    None, None, None, None,
                )?);
            }
            curtain.open_to(0.0)?;
            for half in &curtain.halves {
                let _ = ShowWindow(*half, SW_SHOWNOACTIVATE);
            }
            let _ = DwmFlush();
            Ok(curtain)
        }
    }

    /// 0 is closed, 1 is fully open. The halves get narrower instead of moving
    /// off the edge, where a second monitor may be.
    fn open_to(&self, open: f64) -> windows::core::Result<()> {
        let RECT { left, top, right, bottom } = self.area;
        let (half, height) = ((right - left) / 2, bottom - top);
        let shift = (half as f64 * open) as i32;
        let parts = [
            (left, half - shift, shift),
            (left + half + shift, right - left - half - shift, half),
        ];
        for (window, (x, width, from)) in self.halves.iter().zip(parts) {
            unsafe {
                UpdateLayeredWindow(
                    *window,
                    None,
                    Some(&POINT { x, y: top }),
                    Some(&SIZE { cx: width.max(1), cy: height }),
                    Some(self.picture),
                    Some(&POINT { x: from, y: 0 }),
                    COLORREF(0),
                    None,
                    ULW_OPAQUE,
                )?;
            }
        }
        Ok(())
    }

    fn slide(&self) {
        let start = Instant::now();
        loop {
            let t = (start.elapsed().as_secs_f64() / CURTAIN.as_secs_f64()).min(1.0);
            // Starts gently and ends gently
            let eased = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0 };
            if t >= 1.0 || self.open_to(eased).is_err() {
                return;
            }
            unsafe {
                if DwmFlush().is_err() {
                    std::thread::sleep(Duration::from_millis(8));
                }
            }
        }
    }
}

impl Drop for Curtain {
    fn drop(&mut self) {
        unsafe {
            for half in &self.halves {
                let _ = DestroyWindow(*half);
            }
            SelectObject(self.picture, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.picture);
        }
    }
}

/// Covers the screen with a picture of itself, lets `show` put the room behind
/// it, waits until the room is painted, then slides the picture apart.
pub fn part_curtain(show: impl FnOnce(Option<(i32, i32)>), painted: Receiver<()>) {
    let area = monitor();
    let curtain = area.filter(|_| wants_animations()).and_then(|a| Curtain::hang(a).ok());
    show(area.map(|a| (a.left, a.top)));
    if let Some(curtain) = curtain {
        let _ = painted.recv_timeout(Duration::from_millis(1500));
        curtain.slide();
    }
}
