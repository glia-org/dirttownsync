// The window's only door to the backend: Tauri commands in the app, the in-browser bridge in a plain browser.
import type { ActionError, AppState, CrashMode, CrashQuestion, JoinPreview, ReportInfo, ReportKind, Settings, UpdateMode, UpdateStatus } from './types';

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

async function call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (inTauri) {
    const { invoke } = await import('@tauri-apps/api/core');
    return invoke<T>(cmd, args);
  }
  const b = await import('./bridge');
  return b.invoke<T>(cmd, args);
}

export async function listen<T>(event: string, cb: (payload: T) => void): Promise<() => void> {
  if (inTauri) {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<T>(event, (e) => cb(e.payload));
  }
  const b = await import('./bridge');
  return b.listen(event, cb as (p: unknown) => void);
}

export const api = {
  getState: () => call<AppState>('get_state'),
  devBuild: () => call<boolean>('dev_build'),
  tokenPageUrl: () => call<string>('token_page_url'),
  renameWorld: (world: string, name: string) => call<void>('rename_world', { world, name }),
  shareWorld: (world: string, crew: string) => call<void>('share_world', { world, crew }),
  stopSharing: (world: string) => call<void>('stop_sharing', { world }),
  removeWorld: (world: string) => call<void>('remove_world', { world }),
  restoreVersion: (world: string, version: string) => call<void>('restore_version', { world, version }),
  takeOver: (world: string) => call<void>('take_over', { world }),
  chooseVersion: (world: string, head: string) => call<void>('choose_version', { world, head }),
  sendNow: (world: string) => call<void>('send_now', { world }),
  retryStorageUpdate: (crew: string) => call<void>('retry_storage_update', { crew }),
  createCrewCloudflare: (name: string, apiToken: string) => call<string>('create_crew_cloudflare', { name, apiToken }),
  createCrewFolder: (name: string, folder: string) => call<string>('create_crew_folder', { name, folder }),
  previewJoin: (link: string) => call<JoinPreview>('preview_join', { link }),
  joinCrew: (link: string) => call<void>('join_crew', { link }),
  leaveCrew: (crew: string) => call<void>('leave_crew', { crew }),
  renewInvite: (crew: string) => call<string>('renew_invite', { crew }),
  makeManager: (crew: string, device: string) => call<void>('make_manager', { crew, device }),
  stepDown: (crew: string) => call<void>('step_down', { crew }),
  removeMember: (crew: string, device: string) => call<void>('remove_member', { crew, device }),
  dismissNotice: (id: string) => call<void>('dismiss_notice', { id }),
  setSettings: (settings: Settings) => call<void>('set_settings', { settings }),
  getUpdateStatus: () => call<UpdateStatus>('get_update_status'),
  setUpdateMode: (mode: UpdateMode) => call<UpdateStatus>('set_update_mode', { mode }),
  checkUpdatesNow: () => call<UpdateStatus>('check_updates_now'),
  restartNow: () => call<UpdateStatus>('restart_now'),
  reportInfo: () => call<ReportInfo>('report_info'),
  setCrashMode: (mode: CrashMode) => call<ReportInfo>('set_crash_mode', { mode }),
  reportDiagnostics: () => call<string>('report_diagnostics'),
  /** Resolves with the report ID; rejects with a `SendError`. */
  sendReport: (kind: ReportKind, text: string, contact: string, diagnostics: string | null) => call<string>('send_report', { kind, text, contact, diagnostics }),
  crashQuestion: () => call<CrashQuestion | null>('crash_question'),
  answerCrash: (send: boolean) => call<string[]>('answer_crash', { send }),
  recordUiError: (message: string, stack: string) => call<void>('record_ui_error', { message, stack })
};

export async function openExternal(url: string): Promise<void> {
  if (inTauri) {
    const { openUrl } = await import('@tauri-apps/plugin-opener');
    await openUrl(url);
  } else {
    window.open(url, '_blank', 'noopener');
  }
}

export function isActionError(e: unknown): e is ActionError {
  return typeof e === 'object' && e !== null && 'kind' in e;
}
