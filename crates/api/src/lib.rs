//! Shared contract between the parts of Dirt Town Sync.
//!
//! - [`Store`]: crew storage (spec §5.1). Implemented by `dts-core::DirStore` (local folder,
//!   for tests and development) and `dts-store-cloudflare::CloudflareStore`.
//! - [`Backend`]: what the window can read and do. Implemented by `dts-core::Engine`
//!   (the real thing) and by the app's mock (prototype data, for UI work).
//! - [`AppState`] and its parts: everything the window shows, recomputed by the backend and
//!   pushed to the window as the event [`EVENT_STATE`] whenever it changes.
//!
//! Field names are snake_case in JSON. Times are RFC 3339 UTC strings. Texts the window shows
//! are produced by the window from these values and its EN/DE tables (spec §12, amendments);
//! the backend sends values, not sentences — except `GameRow`, which mirrors the game's own
//! "Laden" list in the game's language.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------- crew storage (spec §5.1)

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    /// When the storage wrote it, by the storage's clock (amendments: clocks).
    pub written_at: String,
}

#[derive(Debug, Clone, thiserror::Error, Serialize, Deserialize, PartialEq, Eq)]
pub enum StoreError {
    #[error("already exists")]
    AlreadyExists,
    #[error("not found")]
    NotFound,
    #[error("not allowed")]
    Unauthorized,
    #[error("removed from the crew")]
    Removed,
    #[error("invite link was renewed")]
    LinkRenewed,
    #[error("too large")]
    TooLarge,
    #[error("rejected")]
    Rejected,
    /// A limit of the storage's plan other than space, e.g. requests per day.
    #[error("storage quota reached")]
    Quota,
    /// The storage has no room left for the file.
    #[error("storage full")]
    StorageFull,
    #[error("network")]
    Network,
    #[error("{0}")]
    Other(String),
}

#[async_trait]
pub trait Store: Send + Sync {
    async fn list(&self, prefix: &str) -> Result<Vec<Entry>, StoreError>;
    async fn read(&self, path: &str) -> Result<Vec<u8>, StoreError>;
    /// Fails with `AlreadyExists` if the path exists.
    async fn write_new(&self, path: &str, data: &[u8]) -> Result<(), StoreError>;
    /// Replaces; only for this device's own paths (`members/<device>.json`, `batons/<device>.json`).
    async fn write_own(&self, path: &str, data: &[u8]) -> Result<(), StoreError>;
    /// Deleting a missing path is not an error.
    async fn delete(&self, path: &str) -> Result<(), StoreError>;
    /// The storage's current time (RFC 3339), for judging claims (amendments: clocks).
    async fn now(&self) -> Result<String, StoreError>;
    /// The largest file the storage takes right now (writes above it fail with `TooLarge`).
    async fn file_limit(&self) -> Result<FileLimit, StoreError> {
        Ok(FileLimit { max: u64::MAX, needs_update: false })
    }
}

/// How large a file a storage takes.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileLimit {
    /// Bytes.
    pub max: u64,
    /// The storage runs older code that takes less than this app could send; it takes more once
    /// it is updated (a Cloudflare crew's Worker, by the creator's app).
    pub needs_update: bool,
}

// ---------------------------------------------------------------- what the window shows

pub const EVENT_STATE: &str = "state";
pub const EVENT_NOTICE: &str = "notice";
pub const EVENT_PROGRESS: &str = "progress";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppState {
    pub device: String,
    pub me: String,
    pub language: Language,
    pub game: GameInfo,
    pub worlds: Vec<WorldView>,
    pub crews: Vec<CrewView>,
    pub settings: Settings,
    /// Bars at the top of the window (spec §10.3), newest first.
    pub notices: Vec<Notice>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
    De,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GameInfo {
    pub found: bool,
    pub running: bool,
    pub account_id: Option<String>,
    pub saves_folder: Option<String>,
    pub version: Option<String>,
    pub steam_build: Option<u64>,
    pub update_waiting: bool,
    /// The game's own language (settings.machine.toml), used for `GameRow`.
    pub language: Option<Language>,
    pub mods: Vec<ModRef>,
    /// The world open in the game right now, if any.
    pub open_world: Option<String>,
    pub hosting: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModRef {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub workshop_item: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldView {
    pub world: String,
    pub name: String,
    pub name_is_suggested: bool,
    /// Slot stem, e.g. `flower_hill`.
    pub site: String,
    /// Display title of the site, e.g. `Flower Hill`.
    pub site_title: String,
    pub slot: Option<String>,
    pub crew: Option<String>,
    pub shared: bool,
    pub state: WorldState,
    pub last_played: Option<Played>,
    pub play_ticks: u64,
    pub size: u64,
    pub game_row: Option<GameRow>,
    pub game_version: Option<String>,
    pub mods: Vec<ModRef>,
    pub versions: Vec<VersionView>,
    /// Problems this PC has with the world's game version or mods (spec §6.10).
    pub warnings: Vec<Difference>,
    /// Set when the world has two (or more) heads (spec §6.2).
    pub fork: Option<ForkView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorldState {
    UpToDate,
    OnlyHere,
    Sending { fraction: f32 },
    Receiving { from: String, fraction: f32 },
    /// A newer version is downloaded and waits until the game is closed.
    WaitingForGame { from: String },
    YouArePlaying,
    Playing { device: String, name: String, since: String },
    StoppedResponding { device: String, name: String, silent_since: String, free_at: String },
    TwoVersions,
    /// A newer version from `from` can't be placed on this PC yet (spec §6.3): with
    /// `needs_update` this PC's game is older ("Newer save waits for a game update"), else
    /// another check failed (`extra.cant_place`).
    CantPlace { from: String, needs_update: bool },
    /// The newest save is over what the crew's storage takes (`limit_mib`). With
    /// `needs_storage_update` the storage runs older code with a lower limit; it is updated by
    /// the app of `updater` (the crew's creator; `None`: this PC). Sent on its own once the
    /// limit allows it.
    TooLarge { limit_mib: u32, needs_storage_update: bool, updater: Option<String> },
    /// The newest save could not be sent because the crew's storage is full; tried again at
    /// `retry_at`.
    StorageFull { retry_at: String },
    /// The newest save could not be sent for another reason; tried again at `retry_at`, or at
    /// once with `send_now`.
    SendFailed { problem: SendProblem, retry_at: String },
    /// The save was deleted in the game. The world stays listed with its earlier versions (the
    /// game's backups and, if shared, the crew's) until it is removed from the list; a shared
    /// world is placed again when a newer version arrives.
    DeletedInGame,
}

/// Why a save could not be sent (`WorldState::SendFailed`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SendProblem {
    /// No connection to the crew's storage (after retries).
    Network,
    /// The storage refused the save.
    Rejected,
    /// A limit of the storage's plan (requests per day).
    Quota,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Played {
    pub at: String,
    pub by: String,
    pub with: Vec<String>,
    pub hosted: bool,
}

/// One row of the game's own "Laden" list, in the game's words (amendments: hint row).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameRow {
    pub saved: String,
    pub size: String,
    pub play: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionView {
    /// Opaque reference for `restore_version`.
    pub id: String,
    pub at: String,
    pub by: Option<String>,
    pub with: Vec<String>,
    pub play_ticks: u64,
    pub on_this_pc: bool,
    pub in_crew: bool,
    pub current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForkView {
    pub heads: Vec<ForkHead>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForkHead {
    /// Opaque reference for `choose_version`.
    pub id: String,
    pub by: String,
    pub at: String,
    pub play_ticks: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrewView {
    pub crew: String,
    pub name: String,
    pub kind: StoreKind,
    pub me_manager: bool,
    pub members: Vec<MemberView>,
    pub differences: Vec<Difference>,
    /// Only for managers (amendments: invite).
    pub invite_link: Option<String>,
    /// How full the crew's storage is. Only for managers, and only for storage with a limit
    /// (a Cloudflare crew); `None` while unknown.
    #[serde(default)]
    pub storage: Option<StorageUse>,
    /// The creator's app could not bring the crew's storage up to this app's version; tried
    /// again after `Timings::upgrade_retry` or with `Backend::retry_storage_update`.
    #[serde(default)]
    pub storage_update_failed: Option<ActionError>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorageUse {
    pub used_bytes: u64,
    pub limit_bytes: u64,
    /// The worlds that take the most, every stored version counted, largest first.
    pub biggest: Vec<WorldUse>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorldUse {
    /// The world's name as the crew sees it.
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StoreKind {
    Cloudflare,
    OneDrive,
    Dropbox,
    GoogleDrive,
    /// Local or shared folder; development and tests only.
    Folder,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberView {
    pub device: String,
    pub name: String,
    pub is_me: bool,
    pub manager: bool,
    pub online: bool,
    pub last_seen: Option<String>,
    pub platform: String,
    pub game_version: Option<String>,
    pub update_waiting: bool,
    pub mods: Vec<ModRef>,
    pub playing: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Difference {
    UpdateWaiting { device: String, name: String },
    OlderGame { device: String, name: String, has: String, needs: String },
    MissingMod { device: String, name: String, mod_name: String, workshop_item: Option<u64> },
    OtherModVersion { device: String, name: String, mod_name: String, workshop_item: Option<u64> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// Start the app at Windows sign-in (in the tray). Off by default.
    #[serde(default)]
    pub start_with_system: bool,
    pub share_new_automatically: bool,
    /// None = follow the system language (amendments: language setting).
    pub language: Option<Language>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { start_with_system: false, share_new_automatically: false, language: None }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Notice {
    pub id: String,
    pub at: String,
    #[serde(flatten)]
    pub kind: NoticeKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NoticeKind {
    NewGameStarted { world: String, earlier_world: Option<String> },
    WorldArrived { world: String, from: String },
    ModWarning { world: String },
    Removed { crew: String },
    LinkRenewed { crew: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Progress {
    pub op: String,
    pub step: String,
    pub fraction: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinPreview {
    pub crew_name: String,
    pub members: Vec<String>,
    pub worlds: u32,
}

#[derive(Debug, Clone, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum ActionError {
    #[error("the game is running")]
    GameRunning,
    #[error("not allowed")]
    NotAllowed,
    #[error("invalid invite link")]
    BadLink,
    #[error("storage: {0}")]
    Store(StoreError),
    #[error("{0}")]
    Other(String),
}

impl From<StoreError> for ActionError {
    fn from(e: StoreError) -> Self {
        ActionError::Store(e)
    }
}

/// Sink the backend uses to push events to the window.
pub trait EventSink: Send + Sync {
    fn state(&self, state: &AppState);
    fn notice(&self, notice: &Notice);
    fn progress(&self, progress: &Progress);
}

/// What the window can do. The app exposes each method as a Tauri command of the same name.
#[async_trait]
pub trait Backend: Send + Sync {
    async fn get_state(&self) -> AppState;

    /// The shell tells whether the app's window is visible; the engine polls the crews faster
    /// while it is, and at once when it becomes visible.
    async fn set_window_visible(&self, _visible: bool) {}

    async fn rename_world(&self, world: &str, name: &str) -> Result<(), ActionError>;
    async fn share_world(&self, world: &str, crew: &str) -> Result<(), ActionError>;
    async fn stop_sharing(&self, world: &str) -> Result<(), ActionError>;
    /// Takes a world that was deleted in the game off this PC's list. The game's backups and the
    /// crew's storage are left alone; a shared world also stops being shared on this PC.
    /// `NotAllowed` for a world whose save still exists.
    async fn remove_world(&self, world: &str) -> Result<(), ActionError>;
    /// Copies the version into a new slot (lowest free number); never overwrites.
    async fn restore_version(&self, world: &str, version: &str) -> Result<(), ActionError>;
    async fn take_over(&self, world: &str) -> Result<(), ActionError>;
    async fn choose_version(&self, world: &str, head: &str) -> Result<(), ActionError>;
    /// Tries again at once to send a world's newest save that could not be sent.
    async fn send_now(&self, world: &str) -> Result<(), ActionError>;
    /// The creator's app tries again at once to update the crew's storage
    /// (`CrewView::storage_update_failed`).
    async fn retry_storage_update(&self, crew: &str) -> Result<(), ActionError>;

    /// Deploys the crew Worker to the creator's Cloudflare account; returns the invite link.
    /// Reports steps through `EventSink::progress` with op `create_crew`.
    async fn create_crew_cloudflare(&self, name: &str, api_token: &str) -> Result<String, ActionError>;
    /// Development and tests: a crew in a local or shared folder.
    async fn create_crew_folder(&self, name: &str, folder: &str) -> Result<String, ActionError>;
    async fn preview_join(&self, link: &str) -> Result<JoinPreview, ActionError>;
    async fn join_crew(&self, link: &str) -> Result<(), ActionError>;
    async fn leave_crew(&self, crew: &str) -> Result<(), ActionError>;
    async fn renew_invite(&self, crew: &str) -> Result<String, ActionError>;
    async fn make_manager(&self, crew: &str, device: &str) -> Result<(), ActionError>;
    async fn step_down(&self, crew: &str) -> Result<(), ActionError>;
    async fn remove_member(&self, crew: &str, device: &str) -> Result<(), ActionError>;

    async fn dismiss_notice(&self, id: &str) -> Result<(), ActionError>;
    async fn set_settings(&self, settings: Settings) -> Result<(), ActionError>;
}

// ---------------------------------------------------------------- kinds of crew storage

/// A connected crew: its storage plus the manager actions its kind supports.
#[async_trait]
pub trait CrewStore: Store {
    /// Devices that manage the crew.
    async fn managers(&self) -> Result<Vec<String>, StoreError>;
    async fn make_manager(&self, device: &str) -> Result<(), StoreError>;
    async fn step_down(&self) -> Result<(), StoreError>;
    async fn remove_member(&self, device: &str) -> Result<(), StoreError>;
    /// Makes a new invite link; existing members keep working where the kind allows it.
    async fn renew_invite(&self) -> Result<String, StoreError>;
    /// The current invite link, if this device may see it (managers only).
    async fn invite_link(&self) -> Result<Option<String>, StoreError>;
    /// How much the storage holds and how much it may hold, for managers; `None` for a storage
    /// without such a limit, for members, or when the storage can't tell.
    async fn usage(&self) -> Result<Option<StoreUsage>, StoreError> {
        Ok(None)
    }
}

/// What a crew's storage holds (`CrewStore::usage`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoreUsage {
    /// Every stored file and unfinished upload.
    pub used_bytes: u64,
    pub limit_bytes: u64,
    /// Bytes per world ID (every stored file under `worlds/<id>/`), largest first.
    pub worlds: Vec<(String, u64)>,
}

/// What the engine keeps (in `crews/<crew>.json` plus the credential store) to reconnect.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrewAddress {
    pub crew: String,
    pub name: String,
    pub kind: StoreKind,
    /// Kind-specific, not secret (Worker URL, folder path, …).
    pub address: String,
    pub created_by_me: bool,
}

pub struct Connected {
    pub address: CrewAddress,
    /// Kind-specific secret for reconnecting (device key, …); goes to the credential store.
    pub secret: String,
    pub store: std::sync::Arc<dyn CrewStore>,
}

/// One kind of crew storage (Cloudflare Worker, folder, later drives).
#[async_trait]
pub trait Connector: Send + Sync {
    fn kind(&self) -> StoreKind;
    /// True if this connector understands the invite link.
    fn handles(&self, link: &str) -> bool;
    /// Creates a new crew. `credential` is kind-specific (Cloudflare API token, folder path).
    async fn create(
        &self,
        name: &str,
        credential: &str,
        device: &str,
        member_name: &str,
        progress: &(dyn Fn(&str, f32) + Send + Sync),
    ) -> Result<Connected, ActionError>;
    async fn preview(&self, link: &str) -> Result<JoinPreview, ActionError>;
    async fn join(&self, link: &str, device: &str, member_name: &str) -> Result<Connected, ActionError>;
    async fn reconnect(&self, address: &CrewAddress, secret: &str, device: &str) -> Result<std::sync::Arc<dyn CrewStore>, ActionError>;
    /// The crew ID an invite link leads to, when the link alone tells (no network).
    fn link_crew(&self, _link: &str) -> Option<String> {
        None
    }
    /// Joins again with the secret this device already holds for the crew, so the kind can keep
    /// it (a Cloudflare crew binds a device ID to its key).
    async fn rejoin(&self, link: &str, device: &str, member_name: &str, _secret: &str) -> Result<Connected, ActionError> {
        self.join(link, device, member_name).await
    }
    /// Brings the crew's storage up to this app's version when it runs older code (a Cloudflare
    /// crew's Worker), keeping its data. `credential` is what `create` was given. `Ok(true)`: it
    /// was upgraded; `Ok(false)`: nothing to do. A failure leaves the storage as it was.
    async fn upgrade(&self, _address: &CrewAddress, _credential: &str) -> Result<bool, ActionError> {
        Ok(false)
    }
}
