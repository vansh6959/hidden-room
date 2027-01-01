//! Starting with Windows, hidden, so the knock works right after signing in.
//!
//! This is the normal per-user list that Task Manager and the Windows settings
//! show under "Startup apps".

use std::ffi::c_void;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::*;

/// Windows passes this back when it starts the app.
pub const HIDDEN: &str = "--hidden";

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows notes that someone switched an app off in its settings.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// The uninstaller removes the entry with the app's own name.
fn name() -> HSTRING {
    HSTRING::from(if crate::test_port().is_some() { "Hidden Room Test" } else { "Hidden Room" })
}

/// Only an installed app stays in one place. A development build does not.
pub fn is_possible() -> bool {
    !cfg!(debug_assertions) || crate::test_port().is_some()
}

fn command() -> Result<String, String> {
    let app = std::env::current_exe().map_err(|e| format!("Could not find the app: {e}"))?;
    Ok(format!("\"{}\" {HIDDEN}", app.display()))
}

fn read(key: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let mut data = vec![0u8; 4096];
    let mut size = data.len() as u32;
    let into = Some(data.as_mut_ptr().cast::<c_void>());
    let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &name(), kind, None, into, Some(&mut size)) };
    result.is_ok().then(|| {
        data.truncate(size as usize);
        data
    })
}

/// Whether someone switched the app off in the Windows settings or Task Manager.
fn switched_off() -> bool {
    // An odd first number means off
    read(APPROVED, RRF_RT_REG_BINARY).is_some_and(|note| note.first().is_some_and(|n| n % 2 == 1))
}

/// Makes sure the knock works after the next sign-in, unless someone said no.
/// Tests must ask for this, or they would leave entries behind.
pub fn keep_on() {
    let wanted = !cfg!(debug_assertions) || crate::test_setting("HIDDEN_ROOM_TEST_STARTUP").is_some();
    if wanted && is_possible() && !is_on() && !switched_off() {
        // The switch on the knock screen shows if this did not work
        let _ = set(true);
    }
}

pub fn is_on() -> bool {
    let Some(saved) = read(RUN, RRF_RT_REG_SZ) else { return false };
    let saved: Vec<u16> = saved.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|c| *c != 0).collect();
    command().is_ok_and(|ours| ours == String::from_utf16_lossy(&saved)) && !switched_off()
}

pub fn set(on: bool) -> Result<(), String> {
    let forget = |key: &str| {
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &name()) };
        if result == ERROR_FILE_NOT_FOUND { Ok(()) } else { result.ok() }
    };
    let result = if on {
        let text: Vec<u16> = command()?.encode_utf16().chain([0]).collect();
        let size = (text.len() * 2) as u32;
        let data = Some(text.as_ptr().cast::<c_void>());
        forget(APPROVED).and_then(|_| {
            unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN), PCWSTR(name().as_ptr()), REG_SZ.0, data, size) }.ok()
        })
    } else {
        forget(RUN).and_then(|_| forget(APPROVED))
    };
    result.map_err(|e| format!("Windows did not save the change: {}", e.message()))?;
    if is_on() == on { Ok(()) } else { Err("Windows did not keep the change.".into()) }
}
