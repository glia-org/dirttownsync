//! Window, tray, single instance, events. No game or crew logic lives here.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use dts_api::{AppState, Backend, EventSink, Language, Notice, Progress, WorldState, EVENT_NOTICE, EVENT_PROGRESS, EVENT_STATE};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder, Wry};

use crate::commands::{self, BackendState};

/// Pushes the backend's events to the window and keeps the tray menu's one-line status current.
struct TauriSink {
    app: AppHandle,
    tray_texts: Mutex<Option<(MenuItem<Wry>, MenuItem<Wry>, MenuItem<Wry>)>>,
}

impl EventSink for TauriSink {
    fn state(&self, state: &AppState) {
        let _ = self.app.emit(EVENT_STATE, state);
        if let Some((status, open, quit)) = self.tray_texts.lock().unwrap().as_ref() {
            let de = state.settings.language.unwrap_or(state.language) == Language::De;
            let _ = status.set_text(status_line(state, de));
            let _ = open.set_text(if de { "Dirt Town Sync öffnen" } else { "Open Dirt Town Sync" });
            let _ = quit.set_text(if de { "Beenden (Teilen stoppt)" } else { "Quit (stops sharing)" });
        }
    }
    fn notice(&self, notice: &Notice) {
        let _ = self.app.emit(EVENT_NOTICE, notice);
    }
    fn progress(&self, progress: &Progress) {
        let _ = self.app.emit(EVENT_PROGRESS, progress);
    }
}

/// The crew's state in one line (tray menu).
fn status_line(s: &AppState, de: bool) -> String {
    let genitive = |n: &str| if !de || n.ends_with(['s', 'ß', 'x', 'z']) { format!("{n}’") } else { format!("{n}s") };
    for w in &s.worlds {
        if let WorldState::StoppedResponding { name, .. } = &w.state {
            return if de { format!("{} PC antwortet nicht mehr", genitive(name)) } else { format!("{}’s PC stopped responding", name) };
        }
    }
    for w in &s.worlds {
        if let WorldState::Playing { name, .. } = &w.state {
            return if de { format!("{name} spielt {}", w.name) } else { format!("{name} is playing {}", w.name) };
        }
    }
    for w in &s.worlds {
        match &w.state {
            WorldState::Receiving { fraction, .. } => {
                let p = (fraction * 100.0).round() as u32;
                return if de { format!("Empfange · {p} %") } else { format!("Receiving {p} %") };
            }
            WorldState::Sending { fraction } => {
                let p = (fraction * 100.0).round() as u32;
                return if de { format!("Sende · {p} %") } else { format!("Sending {p} %") };
            }
            _ => {}
        }
    }
    let diffs: usize = s.crews.iter().map(|c| c.differences.len()).sum();
    if diffs > 0 {
        return if de { format!("{diffs} Unterschiede bei Spiel oder Mods") } else { format!("{diffs} differences in game or mods") };
    }
    if s.crews.is_empty() {
        return if de { "Noch keine Crew".into() } else { "No crew yet".into() };
    }
    if de { "Bereit zum gemeinsamen Spielen".into() } else { "Ready to play together".into() }
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// The data folder: `DTS_DATA_DIR` when set (two test instances), else the app's own.
fn data_dir_override() -> Option<PathBuf> {
    std::env::var_os("DTS_DATA_DIR").map(PathBuf::from)
}

/// Single instance keyed on the data folder. The default folder uses the Tauri plugin (a second start
/// passes its arguments, such as a deep link, to the first). A folder named by `DTS_DATA_DIR` is
/// guarded by a lock file in it, so two test instances with different folders can run side by side.
fn lock_data_dir(dir: &PathBuf) -> Option<std::fs::File> {
    let _ = std::fs::create_dir_all(dir);
    let file = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(dir.join("app.lock")).ok()?;
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(_) => None,
    }
}

pub fn run() {
    let custom_dir = data_dir_override();
    let _lock = match &custom_dir {
        Some(dir) => match lock_data_dir(dir) {
            Some(f) => Some(f),
            None => {
                eprintln!("Dirt Town Sync is already running with this data folder.");
                return;
            }
        },
        None => None,
    };
    // A second instance needs its own WebView2 data folder too: WebView2 refuses to share one
    // between processes started with different options.
    if let Some(dir) = &custom_dir {
        if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_none() {
            std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", dir.join("webview"));
        }
    }

    let mut builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());
    if custom_dir.is_none() {
        builder = builder
            .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| show_main(app)))
            .plugin(tauri_plugin_window_state::Builder::default().build());
    }
    builder
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let handle = app.handle().clone();
            let sink = Arc::new(TauriSink { app: handle.clone(), tray_texts: Mutex::new(None) });

            // Backend: the mock with DTS_MOCK=1, else whatever `make_backend` returns.
            let backend: Arc<dyn Backend> = if std::env::var("DTS_MOCK").map(|v| v == "1").unwrap_or(false) {
                Arc::new(crate::mock::MockBackend::new(sink.clone()))
            } else {
                tauri::async_runtime::block_on(crate::backend::make_backend(sink.clone()))
                    .map_err(|e| format!("Dirt Town Sync could not start: {e}"))?
            };
            let initial = tauri::async_runtime::block_on(backend.get_state());
            app.manage(BackendState(backend.clone()));

            // Updates: a version downloaded earlier is installed here, before the window opens.
            let update_ctl = crate::updates::UpdateCtl::new(handle.clone(), dts_core::local::default_data_dir());
            app.manage(update_ctl.clone());
            if crate::updates::enabled() {
                update_ctl.restore_pending();
                update_ctl.install_on_start(&initial);
                crate::updates::spawn(update_ctl, backend);
            }

            // Tray: status line, open, quit.
            let de = initial.settings.language.unwrap_or(initial.language) == Language::De;
            let status = MenuItem::with_id(app, "status", status_line(&initial, de), false, None::<&str>)?;
            let open = MenuItem::with_id(app, "open", if de { "Dirt Town Sync öffnen" } else { "Open Dirt Town Sync" }, true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", if de { "Beenden (Teilen stoppt)" } else { "Quit (stops sharing)" }, true, None::<&str>)?;
            let sep1 = PredefinedMenuItem::separator(app)?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let menu = Menu::with_items(app, &[&status, &sep1, &open, &sep2, &quit])?;
            *sink.tray_texts.lock().unwrap() = Some((status, open, quit));
            TrayIconBuilder::with_id("main")
                .icon(tauri::include_image!("icons/tray.png"))
                .tooltip("Dirt Town Sync")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => show_main(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;

            // Deep link dirttown-sync://...: show the window; the UI opens the join dialog.
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                #[cfg(any(windows, target_os = "linux"))]
                if cfg!(debug_assertions) && custom_dir_is_none() {
                    let _ = app.deep_link().register_all();
                }
                let h = handle.clone();
                app.deep_link().on_open_url(move |event| {
                    let urls: Vec<String> = event.urls().iter().map(|u| u.to_string()).collect();
                    let _ = h.emit("deep-link", urls);
                    show_main(&h);
                });
            }

            // The window is made here, not by the config, so that an update can install before it opens.
            for config in app.config().app.windows.iter() {
                WebviewWindowBuilder::from_config(app.handle(), config)?.build()?;
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window hides it to the tray; "Quit" in the tray ends the app.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::rename_world,
            commands::share_world,
            commands::stop_sharing,
            commands::remove_world,
            commands::restore_version,
            commands::take_over,
            commands::choose_version,
            commands::create_crew_cloudflare,
            commands::create_crew_folder,
            commands::preview_join,
            commands::join_crew,
            commands::leave_crew,
            commands::renew_invite,
            commands::make_manager,
            commands::step_down,
            commands::remove_member,
            commands::dismiss_notice,
            commands::set_settings,
            commands::dev_build,
            commands::token_page_url,
            crate::updates::get_update_status,
            crate::updates::set_update_mode,
            crate::updates::check_updates_now,
            crate::updates::restart_now,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Dirt Town Sync");
}

#[allow(dead_code)]
fn custom_dir_is_none() -> bool {
    data_dir_override().is_none()
}
