// Mirrors crates/api/src/lib.rs (snake_case JSON). Keep in step with the contract.

export type Language = 'en' | 'de';

export interface ModRef { id: string; name: string; fingerprint: string; workshop_item: number | null }

export interface GameInfo {
  found: boolean; running: boolean; account_id: string | null; saves_folder: string | null; version: string | null;
  steam_build: number | null; update_waiting: boolean; language: Language | null; mods: ModRef[]; open_world: string | null; hosting: boolean;
}

export type WorldState =
  | { kind: 'up_to_date' }
  | { kind: 'only_here' }
  | { kind: 'sending'; fraction: number }
  | { kind: 'receiving'; from: string; fraction: number }
  | { kind: 'waiting_for_game'; from: string }
  | { kind: 'you_are_playing' }
  | { kind: 'playing'; device: string; name: string; since: string }
  | { kind: 'stopped_responding'; device: string; name: string; silent_since: string; free_at: string }
  | { kind: 'cant_place'; from: string; needs_update: boolean }
  | { kind: 'too_large'; limit_mib: number; needs_storage_update: boolean; updater: string | null }
  | { kind: 'storage_full'; retry_at: string }
  | { kind: 'send_failed'; problem: SendProblem; retry_at: string }
  | { kind: 'two_versions' }
  | { kind: 'deleted_in_game' };

export type SendProblem = 'network' | 'rejected' | 'quota' | 'other';

export interface Played { at: string; by: string; with: string[]; hosted: boolean }
export interface GameRow { saved: string; size: string; play: string }
export interface VersionView {
  id: string; at: string; by: string | null; with: string[]; play_ticks: number; on_this_pc: boolean; in_crew: boolean; current: boolean;
}
export interface ForkHead { id: string; by: string; at: string; play_ticks: number }
export interface ForkView { heads: ForkHead[] }

export type Difference =
  | { kind: 'update_waiting'; device: string; name: string }
  | { kind: 'older_game'; device: string; name: string; has: string; needs: string }
  | { kind: 'missing_mod'; device: string; name: string; mod_name: string; workshop_item: number | null }
  | { kind: 'other_mod_version'; device: string; name: string; mod_name: string; workshop_item: number | null };

export interface WorldView {
  world: string; name: string; name_is_suggested: boolean; site: string; site_title: string; slot: string | null; crew: string | null;
  shared: boolean; state: WorldState; last_played: Played | null; play_ticks: number; size: number; game_row: GameRow | null;
  game_version: string | null; mods: ModRef[]; versions: VersionView[]; warnings: Difference[]; fork: ForkView | null;
}

export type StoreKind = 'cloudflare' | 'one_drive' | 'dropbox' | 'google_drive' | 'folder';

export interface MemberView {
  device: string; name: string; is_me: boolean; manager: boolean; online: boolean; last_seen: string | null; platform: string;
  game_version: string | null; update_waiting: boolean; mods: ModRef[]; playing: string | null;
}
export interface WorldUse { name: string; bytes: number }
/** How full the crew's storage is; only for managers. */
export interface StorageUse { used_bytes: number; limit_bytes: number; biggest: WorldUse[] }
export interface CrewView {
  crew: string; name: string; kind: StoreKind; me_manager: boolean; members: MemberView[]; differences: Difference[]; invite_link: string | null;
  storage: StorageUse | null;
  /** Why this PC (the crew's creator) couldn't update the crew's storage. */
  storage_update_failed: ActionError | null;
  /** Not in the contract yet: who set the crew up (the owner of its storage). Without it the window names no owner. */
  created_by?: string | null;
  /** Not in the contract yet: the crew's storage cannot be reached right now (spec 10.2). */
  offline?: boolean;
}
export type UpdateMode = 'automatic' | 'tell_me' | 'off';
/** The app's own update state (not part of the backend contract): see src-tauri/src/updates.rs. */
export interface UpdateStatus {
  mode: UpdateMode; version: string; ready: string | null; checking: boolean; waiting: boolean; outcome: 'up_to_date' | 'ready' | 'failed' | null;
}
export type CrashMode = 'ask' | 'always' | 'never';
export type ReportKind = 'problem' | 'idea';
/** Reports and crash reports (not part of the backend contract): see src-tauri/src/reports.rs. */
export interface ReportInfo { can_send: boolean; crash_mode: CrashMode }
export interface CrashQuestion { fatal: boolean; text: string }
export type SendError =
  | { kind: 'not_set_up' } | { kind: 'no_connection' } | { kind: 'no_answer' }
  | { kind: 'busy'; status: number } | { kind: 'refused'; status: number };
export interface Settings { start_with_system: boolean; share_new_automatically: boolean; language: Language | null }

export type NoticeKind =
  | { kind: 'new_game_started'; world: string; earlier_world: string | null }
  | { kind: 'world_arrived'; world: string; from: string }
  | { kind: 'mod_warning'; world: string }
  | { kind: 'removed'; crew: string }
  | { kind: 'link_renewed'; crew: string };
export type Notice = { id: string; at: string } & NoticeKind;

export interface AppState {
  device: string; me: string; language: Language; game: GameInfo; worlds: WorldView[]; crews: CrewView[]; settings: Settings; notices: Notice[];
}
export interface Progress { op: string; step: string; fraction: number }
export interface JoinPreview { crew_name: string; members: string[]; worlds: number }

export type ActionError =
  | { kind: 'game_running' }
  | { kind: 'not_allowed' }
  | { kind: 'bad_link' }
  | { kind: 'store'; detail: string | { Other: string } }
  | { kind: 'other'; detail: string };
