//! One Tauri command per `Backend` method, same name, camelCase arguments on the JS side.

use std::sync::Arc;

use dts_api::{ActionError, AppState, Backend, JoinPreview, Settings};
use tauri::State;

pub struct BackendState(pub Arc<dyn Backend>);

type R<T> = Result<T, ActionError>;

#[tauri::command]
pub async fn get_state(b: State<'_, BackendState>) -> Result<AppState, ActionError> {
    Ok(b.0.get_state().await)
}
#[tauri::command]
pub async fn rename_world(b: State<'_, BackendState>, world: String, name: String) -> R<()> {
    b.0.rename_world(&world, &name).await
}
#[tauri::command]
pub async fn share_world(b: State<'_, BackendState>, world: String, crew: String) -> R<()> {
    b.0.share_world(&world, &crew).await
}
#[tauri::command]
pub async fn stop_sharing(b: State<'_, BackendState>, world: String) -> R<()> {
    b.0.stop_sharing(&world).await
}
#[tauri::command]
pub async fn remove_world(b: State<'_, BackendState>, world: String) -> R<()> {
    b.0.remove_world(&world).await
}
#[tauri::command]
pub async fn restore_version(b: State<'_, BackendState>, world: String, version: String) -> R<()> {
    b.0.restore_version(&world, &version).await
}
#[tauri::command]
pub async fn take_over(b: State<'_, BackendState>, world: String) -> R<()> {
    b.0.take_over(&world).await
}
#[tauri::command]
pub async fn send_now(b: State<'_, BackendState>, world: String) -> R<()> {
    b.0.send_now(&world).await
}
#[tauri::command]
pub async fn retry_storage_update(b: State<'_, BackendState>, crew: String) -> R<()> {
    b.0.retry_storage_update(&crew).await
}
#[tauri::command]
pub async fn choose_version(b: State<'_, BackendState>, world: String, head: String) -> R<()> {
    b.0.choose_version(&world, &head).await
}
#[tauri::command]
pub async fn create_crew_cloudflare(b: State<'_, BackendState>, name: String, api_token: String) -> R<String> {
    b.0.create_crew_cloudflare(&name, &api_token).await
}
#[tauri::command]
pub async fn create_crew_folder(b: State<'_, BackendState>, name: String, folder: String) -> R<String> {
    b.0.create_crew_folder(&name, &folder).await
}
#[tauri::command]
pub async fn preview_join(b: State<'_, BackendState>, link: String) -> R<JoinPreview> {
    b.0.preview_join(&link).await
}
#[tauri::command]
pub async fn join_crew(b: State<'_, BackendState>, link: String) -> R<()> {
    b.0.join_crew(&link).await
}
#[tauri::command]
pub async fn leave_crew(b: State<'_, BackendState>, crew: String) -> R<()> {
    b.0.leave_crew(&crew).await
}
#[tauri::command]
pub async fn renew_invite(b: State<'_, BackendState>, crew: String) -> R<String> {
    b.0.renew_invite(&crew).await
}
#[tauri::command]
pub async fn make_manager(b: State<'_, BackendState>, crew: String, device: String) -> R<()> {
    b.0.make_manager(&crew, &device).await
}
#[tauri::command]
pub async fn step_down(b: State<'_, BackendState>, crew: String) -> R<()> {
    b.0.step_down(&crew).await
}
#[tauri::command]
pub async fn remove_member(b: State<'_, BackendState>, crew: String, device: String) -> R<()> {
    b.0.remove_member(&crew, &device).await
}
#[tauri::command]
pub async fn dismiss_notice(b: State<'_, BackendState>, id: String) -> R<()> {
    b.0.dismiss_notice(&id).await
}
#[tauri::command]
pub async fn set_settings(app: tauri::AppHandle, b: State<'_, BackendState>, settings: Settings) -> R<()> {
    let want = settings.start_with_system;
    b.0.set_settings(settings).await?;
    crate::autostart::apply(&app, want);
    Ok(())
}

/// The Cloudflare token page with the permissions filled in.
#[tauri::command]
pub fn token_page_url() -> &'static str {
    dts_store_cloudflare::TOKEN_PAGE_URL
}

/// Not part of `Backend`: the window shows a "Use a folder" link for development only.
#[tauri::command]
pub fn dev_build() -> bool {
    cfg!(debug_assertions) || std::env::var_os("DTS_DEV").is_some()
}
