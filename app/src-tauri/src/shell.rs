//! Window, tray, single instance, events. No game or crew logic lives here.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dts_api::{AppState, Backend, EventSink, Language, Notice, Progress, WorldState, EVENT_NOTICE, EVENT_PROGRESS, EVENT_STATE};
use dts_core::applog;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewWindowBuilder, Wry};
use tauri_plugin_notification::NotificationExt;

use crate::commands::{self, BackendState};

/// Pushes the backend's events to the window and keeps the tray menu's one-line status current.
struct TauriSink {
    app: AppHandle,
    tray_texts: Mutex<Option<TrayTexts>>,
    /// The tray's "restart and update" entry and tooltip, and the language they are written in.
    update_tray: Mutex<Option<UpdateTray>>,
    de: AtomicBool,
}

struct TrayTexts {
    status: MenuItem<Wry>,
    open: MenuItem<Wry>,
    report: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

fn open_text(de: bool) -> &'static str {
    if de { "Dirt Town Sync öffnen" } else { "Open Dirt Town Sync" }
}
fn report_text(de: bool) -> &'static str {
    if de { "Problem oder Idee melden …" } else { "Report a problem or idea…" }
}
fn quit_text(de: bool) -> &'static str {
    if de { "Beenden (Teilen stoppt)" } else { "Quit (stops sharing)" }
}

/// Sent to the window when the player picks "Report a problem or idea…" in the tray.
const EVENT_OPEN_REPORT: &str = "open-report";

/// Names this PC has seen go into the log's masking: Steam names, world names the players gave, the account number.
fn note_names(state: &AppState) {
    applog::note_name(&state.me);
    for c in &state.crews {
        for m in &c.members {
            applog::note_name(&m.name);
        }
    }
    for w in state.worlds.iter().filter(|w| !w.name_is_suggested) {
        applog::note_world(&w.name);
    }
    if let Some(a) = &state.game.account_id {
        applog::note_account(a);
    }
}

struct UpdateTray {
    tray: TrayIcon<Wry>,
    menu: Menu<Wry>,
    item: MenuItem<Wry>,
    sep: PredefinedMenuItem<Wry>,
    /// The version that is ready; the entry is in the menu exactly while this is set.
    ready: Option<String>,
    in_menu: bool,
}

impl TauriSink {
    /// Brings the tray's update entry and tooltip in line with `ready` and the language.
    fn apply_update_tray(&self) {
        let de = self.de.load(Ordering::Relaxed);
        let mut g = self.update_tray.lock().unwrap();
        let Some(t) = g.as_mut() else { return };
        match t.ready.clone() {
            Some(v) => {
                let _ = t.item.set_text(update_menu_text(&v, de));
                let _ = t.tray.set_tooltip(Some(update_tooltip(&v, de)));
                if !t.in_menu {
                    t.in_menu = t.menu.insert_items(&[&t.item, &t.sep], 0).is_ok();
                }
            }
            None => {
                let _ = t.tray.set_tooltip(Some("Dirt Town Sync"));
                if t.in_menu {
                    let _ = t.menu.remove(&t.item);
                    let _ = t.menu.remove(&t.sep);
                    t.in_menu = false;
                }
            }
        }
    }
}

fn update_menu_text(v: &str, de: bool) -> String {
    if de { format!("Neu starten und auf {v} aktualisieren") } else { format!("Restart and update to {v}") }
}
fn update_tooltip(v: &str, de: bool) -> String {
    if de { format!("Dirt Town Sync – Update {v} bereit") } else { format!("Dirt Town Sync – update {v} ready") }
}
fn update_notice_texts(v: &str, de: bool) -> (String, String) {
    if de {
        (format!("Dirt Town Sync {v} ist bereit"), "Es wird beim nächsten Start installiert. Klick, um jetzt neu zu starten.".into())
    } else {
        (format!("Dirt Town Sync {v} is ready"), "It installs the next time the app starts. Click to restart now.".into())
    }
}

/// Tells the tray which version is ready (`None`: none).
pub fn set_update_ready(app: &AppHandle, ready: Option<String>) {
    let Some(sink) = app.try_state::<Arc<TauriSink>>() else { return };
    if let Some(t) = sink.update_tray.lock().unwrap().as_mut() {
        t.ready = ready;
    }
    sink.apply_update_tray();
}

/// Shows the Windows notification that a version is ready. In the installed app it is a toast of the app's own
/// identifier, and a click opens the window and asks the UI to show the restart dialog (`update-clicked`).
/// Anywhere else (dev and unpacked builds have no registered identifier) it is the plugin's plain notification,
/// which only informs; the tray entry and the window's bar do the restart.
pub fn notify_update_ready(app: &AppHandle, version: &str) {
    let de = app.try_state::<Arc<TauriSink>>().is_some_and(|s| s.de.load(Ordering::Relaxed));
    let (title, body) = update_notice_texts(version, de);
    #[cfg(windows)]
    if installed_build() {
        let (h, v) = (app.clone(), version.to_string());
        let shown = tauri_winrt_notification::Toast::new(&app.config().identifier)
            .title(&title)
            .text1(&body)
            .on_activated(move |_| {
                show_main(&h);
                let _ = h.emit(EVENT_UPDATE_CLICKED, v.clone());
                Ok(())
            })
            .show();
        match shown {
            Ok(()) => return,
            Err(e) => applog::warn(&format!("update toast failed, using the plain notification: {e}")),
        }
    }
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        applog::warn(&format!("update notification failed: {e}"));
    }
}

/// Sent to the window when the player clicks the "update ready" notification; the payload is the version.
const EVENT_UPDATE_CLICKED: &str = "update-clicked";

/// True when the app runs from an installation (the installer registers the app's identifier for toasts), the
/// same test the notification plugin makes: not from cargo's `target/debug` or `target/release`.
#[cfg(windows)]
fn installed_build() -> bool {
    if cfg!(debug_assertions) || tauri::is_dev() {
        return false;
    }
    let sep = std::path::MAIN_SEPARATOR;
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.display().to_string()))
        .is_some_and(|d| !(d.ends_with(&format!("{sep}target{sep}debug")) || d.ends_with(&format!("{sep}target{sep}release"))))
}

impl EventSink for TauriSink {
    fn state(&self, state: &AppState) {
        note_names(state);
        let _ = self.app.emit(EVENT_STATE, state);
        let guard = self.tray_texts.lock().unwrap();
        if let Some(t) = guard.as_ref() {
            let de = state.settings.language.unwrap_or(state.language) == Language::De;
            let changed = self.de.swap(de, Ordering::Relaxed) != de;
            let _ = t.status.set_text(status_line(state, de));
            let _ = t.open.set_text(open_text(de));
            let _ = t.report.set_text(report_text(de));
            let _ = t.quit.set_text(quit_text(de));
            if changed {
                drop(guard);
                self.apply_update_tray();
            }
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
    if let Some(ctl) = app.try_state::<Arc<crate::updates::UpdateCtl>>() {
        ctl.check_on_window_shown();
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    set_window_visible(app, true);
}

/// Tells the engine whether the window is on screen: it checks the crew more often then.
fn set_window_visible(app: &AppHandle, visible: bool) {
    if let Some(b) = app.try_state::<BackendState>() {
        let backend = b.0.clone();
        tauri::async_runtime::spawn(async move { backend.set_window_visible(visible).await });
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
    // The app log and crash records, before anything else can go wrong.
    let data_dir = dts_core::local::default_data_dir();
    applog::init(&data_dir);
    crate::reports::install_panic_hook(data_dir.clone());
    let custom_dir = data_dir_override();
    let _lock = match &custom_dir {
        Some(dir) => match lock_data_dir(dir) {
            Some(f) => Some(f),
            None => {
                applog::info("not started: already running with this data folder");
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
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![crate::autostart::AUTOSTART_ARG])))
        .setup(move |app| {
            let handle = app.handle().clone();
            let info = crate::reports::app_info();
            applog::info(&format!("Dirt Town Sync {} started ({} build, {})", info.version, info.build, info.os));
            let sink = Arc::new(TauriSink { app: handle.clone(), tray_texts: Mutex::new(None), update_tray: Mutex::new(None), de: AtomicBool::new(false) });
            app.manage(sink.clone());

            // Backend: the mock with DTS_MOCK=1, else whatever `make_backend` returns.
            let backend: Arc<dyn Backend> = if std::env::var("DTS_MOCK").map(|v| v == "1").unwrap_or(false) {
                Arc::new(crate::mock::MockBackend::new(sink.clone()))
            } else {
                tauri::async_runtime::block_on(crate::backend::make_backend(sink.clone()))
                    .map_err(|e| format!("Dirt Town Sync could not start: {e}"))?
            };
            let initial = tauri::async_runtime::block_on(backend.get_state());
            note_names(&initial);
            app.manage(BackendState(backend.clone()));

            // Reports: crash records from earlier runs go now with "Always send"; "Ask" waits for the window.
            let reports = crate::reports::Reports::new(data_dir.clone(), crate::reports::Reports::app_endpoint());
            app.manage(reports.clone());
            let can_report = reports.info().can_send;
            if reports.start_action() == crate::reports::OnStart::Send {
                tauri::async_runtime::spawn(async move { reports.send_waiting().await });
            }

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
            let open = MenuItem::with_id(app, "open", open_text(de), true, None::<&str>)?;
            // Greyed in a build that can't send; Settings says why.
            let report = MenuItem::with_id(app, "report", report_text(de), can_report, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", quit_text(de), true, None::<&str>)?;
            let sep1 = PredefinedMenuItem::separator(app)?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let update_item = MenuItem::with_id(app, "update", "", true, None::<&str>)?;
            let update_sep = PredefinedMenuItem::separator(app)?;
            sink.de.store(de, Ordering::Relaxed);
            let menu = Menu::with_items(app, &[&status, &sep1, &open, &report, &sep2, &quit])?;
            *sink.tray_texts.lock().unwrap() = Some(TrayTexts { status, open, report, quit });
            let tray = TrayIconBuilder::with_id("main")
                .icon(tauri::include_image!("icons/tray.png"))
                .tooltip("Dirt Town Sync")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => show_main(app),
                    "report" => {
                        show_main(app);
                        let _ = app.emit(EVENT_OPEN_REPORT, ());
                    }
                    "update" => {
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let (Some(ctl), Some(b)) =
                                (app.try_state::<Arc<crate::updates::UpdateCtl>>(), app.try_state::<BackendState>())
                            else {
                                return;
                            };
                            let state = b.0.get_state().await;
                            ctl.request_restart(&state);
                        });
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;
            *sink.update_tray.lock().unwrap() = Some(UpdateTray {
                tray,
                menu: menu.clone(),
                item: update_item,
                sep: update_sep,
                ready: None,
                in_menu: false,
            });
            set_update_ready(&handle, app.state::<Arc<crate::updates::UpdateCtl>>().status().ready);
            if std::env::var("DTS_TEST_UPDATE_NOTICE").map(|v| v == "1").unwrap_or(false) {
                set_update_ready(&handle, Some("9.9.9".into()));
                notify_update_ready(&handle, "9.9.9");
            }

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
            let hidden = crate::autostart::started_by_autostart();
            for config in app.config().app.windows.iter() {
                let w = WebviewWindowBuilder::from_config(app.handle(), config)?.visible(!hidden).build()?;
                if hidden {
                    // The window-state plugin may have shown it again when restoring its position.
                    let _ = w.hide();
                }
            }
            crate::autostart::apply(app.handle(), initial.settings.start_with_system);
            let visible = app.get_webview_window("main").and_then(|w| w.is_visible().ok()).unwrap_or(false);
            set_window_visible(app.handle(), visible);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window hides it to the tray; "Quit" in the tray ends the app.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                set_window_visible(window.app_handle(), false);
            }
            if let tauri::WindowEvent::Focused(true) = event {
                set_window_visible(window.app_handle(), true);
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
            commands::send_now,
            commands::retry_storage_update,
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
            crate::reports::report_info,
            crate::reports::set_crash_mode,
            crate::reports::report_diagnostics,
            crate::reports::send_report,
            crate::reports::crash_question,
            crate::reports::answer_crash,
            crate::reports::record_ui_error,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Dirt Town Sync");
}

#[allow(dead_code)]
fn custom_dir_is_none() -> bool {
    data_dir_override().is_none()
}
