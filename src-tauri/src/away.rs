//! Locks the vault when nobody is there: after some minutes without mouse or
//! keyboard, and at once when Windows locks or goes to sleep.

use std::sync::OnceLock;
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{PBT_APMSUSPEND, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK};

/// Choices in minutes. 0 means never.
pub const CHOICES: [u32; 6] = [2, 5, 10, 15, 30, 0];
pub const DEFAULT: u32 = 5;

const LOOK: Duration = Duration::from_secs(2);
/// A longer gap between two looks means that the PC was asleep.
const ASLEEP: Duration = Duration::from_secs(30);

static APP: OnceLock<AppHandle> = OnceLock::new();

/// How long mouse and keyboard were not used, in any app.
fn idle() -> Duration {
    if let Some(file) = crate::test_setting("HIDDEN_ROOM_TEST_IDLE") {
        let seconds = std::fs::read_to_string(file).ok().and_then(|s| s.trim().parse().ok());
        return Duration::from_secs(seconds.unwrap_or(0));
    }
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut last).as_bool() {
            return Duration::ZERO;
        }
        // This clock starts over after 49 days
        Duration::from_millis(GetTickCount().wrapping_sub(last.dwTime) as u64)
    }
}

/// Call on the main thread, which owns the window.
pub fn watch(app: &AppHandle, window: HWND) {
    let _ = APP.set(app.clone());
    unsafe {
        let _ = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
        let _ = SetWindowSubclass(window, Some(heard), 1, 0);
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let mut last = SystemTime::now();
        loop {
            std::thread::sleep(LOOK);
            let now = SystemTime::now();
            if now.duration_since(last).is_ok_and(|gap| gap > ASLEEP) {
                crate::lock_room(&app, "Locked because the PC was asleep.");
            }
            last = now;
            let minutes = app.state::<crate::App>().away_minutes();
            if minutes > 0 && idle() >= Duration::from_secs(minutes as u64 * 60) {
                let to_lock = app.clone();
                let _ = app.run_on_main_thread(move || {
                    // Not in the middle of a film, a download or a backup
                    if !to_lock.state::<crate::App>().is_working() && !crate::web::is_working() {
                        crate::lock_room(&to_lock, "Locked because nobody used the PC for a while.");
                    }
                });
            }
        }
    });
}

unsafe extern "system" fn heard(window: HWND, message: u32, what: WPARAM, more: LPARAM, _: usize, _: usize) -> LRESULT {
    let why = match (message, what.0 as u32) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => Some("Locked together with Windows."),
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => Some("Locked because the PC went to sleep."),
        _ => None,
    };
    if let (Some(why), Some(app)) = (why, APP.get()) {
        crate::lock_room(app, why);
    }
    unsafe { DefSubclassProc(window, message, what, more) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn knows_how_long_the_pc_is_idle() {
        assert!(super::idle() < std::time::Duration::from_secs(30 * 24 * 3600));
    }
}
