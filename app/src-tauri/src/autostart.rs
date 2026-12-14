//! "Start with Windows": the registration follows the setting. The setting is the source of truth:
//! at every start the app re-applies it, so an entry removed in Windows' startup apps comes back
//! while the setting is on. An autostart start passes `AUTOSTART_ARG` and opens in the tray only.

use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;

pub const AUTOSTART_ARG: &str = "--autostart";

/// True when this start came from the registered entry (window stays hidden).
pub fn started_by_autostart() -> bool {
    std::env::args().any(|a| a == AUTOSTART_ARG)
}

/// What to do so the registration matches the setting (`None`: nothing).
pub fn action(want: bool, registered: bool) -> Option<bool> {
    (want != registered).then_some(want)
}

/// Test instances (own data folder) and the mock never touch the registration: it is per app identity.
fn manages_registration() -> bool {
    std::env::var_os("DTS_DATA_DIR").is_none() && std::env::var("DTS_MOCK").map(|v| v != "1").unwrap_or(true)
}

pub fn apply(app: &AppHandle, want: bool) {
    if !manages_registration() {
        return;
    }
    let m = app.autolaunch();
    let registered = m.is_enabled().unwrap_or(false);
    let res = match action(want, registered) {
        Some(true) => m.enable(),
        Some(false) => m.disable(),
        None => return,
    };
    if let Err(e) = res {
        dts_core::applog::warn(&format!("start with Windows: could not update the registration: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::action;

    #[test]
    fn registration_follows_setting() {
        assert_eq!(action(true, false), Some(true));
        assert_eq!(action(false, true), Some(false));
        assert_eq!(action(true, true), None);
        assert_eq!(action(false, false), None);
    }
}
