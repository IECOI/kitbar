import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  BootstrapProgress,
  DaemonSnapshot,
  DoctorReport,
  ReadLogsResponse,
  UpdateSettingsParams,
} from "./protocol.generated";

export type {
  ActionType,
  BootstrapProgress,
  BranchSummaryView,
  DaemonSnapshot,
  DoctorCheckItem,
  DoctorReport,
  DoctorStatus,
  OverallHealth,
  ReadLogsResponse,
  ReleaseEntryView,
  ReleaseNotesView,
  SystemAction,
  SystemKind,
  SystemRunState,
  SystemStatusView,
  UpdateSettingsParams,
} from "./protocol.generated";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export const kitbarApi = {
  getSnapshot: () => invoke<DaemonSnapshot>("get_snapshot"),
  syncCatalog: () => invoke<DaemonSnapshot>("sync_catalog"),
  startSystem: (systemId: string) =>
    invoke<DaemonSnapshot>("start_system", { systemId }),
  stopSystem: (systemId: string) =>
    invoke<DaemonSnapshot>("stop_system", { systemId }),
  restartSystem: (systemId: string) =>
    invoke<DaemonSnapshot>("restart_system", { systemId }),
  upgradeSystem: (systemId: string) =>
    invoke<DaemonSnapshot>("upgrade_system", { systemId }),
  rollbackSystem: (systemId: string, version: string | null = null) =>
    invoke<DaemonSnapshot>("rollback_system", { systemId, version }),
  switchBranch: (
    systemId: string,
    branch: string | null,
    apply = true,
  ) => invoke<DaemonSnapshot>("switch_branch", { systemId, branch, apply }),
  switchVersion: (systemId: string, version: string) =>
    invoke<DaemonSnapshot>("switch_version", { systemId, version }),
  readLogs: (systemId: string, lines = 200) =>
    invoke<ReadLogsResponse>("read_logs", { systemId, lines }),
  runDoctor: () => invoke<DoctorReport>("run_doctor"),
  fixDoctor: (checkId: string | null = null) =>
    invoke<DoctorReport>("fix_doctor", { checkId }),
  updateSettings: (params: UpdateSettingsParams) =>
    invoke<DaemonSnapshot>("update_settings", { params }),
  getDiagnostics: () => invoke<string>("get_diagnostics"),
  setPinned: (pinned: boolean) => invoke<void>("set_pinned", { pinned }),
  hidePopover: () => invoke<void>("hide_popover"),
  openExternalUrl: (url: string) =>
    invoke<void>("open_external_url", { url }),
  openLogsDir: (systemId: string | null = null) =>
    invoke<void>("open_logs_dir", { systemId }),
  openHomeDir: () => invoke<void>("open_home_dir"),
  quitApp: () => invoke<void>("quit_app"),
};

export async function subscribeDaemonEvents(handlers: {
  onSnapshot: (snap: DaemonSnapshot) => void;
  onBootstrap: (prog: BootstrapProgress) => void;
  onLogLine: (payload: { systemId: string; line: string }) => void;
}): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  const unlisteners = await Promise.all([
    listen<DaemonSnapshot>("kitbar://snapshot", (e) =>
      handlers.onSnapshot(e.payload),
    ),
    listen<BootstrapProgress>("kitbar://bootstrap", (e) =>
      handlers.onBootstrap(e.payload),
    ),
    listen<{ systemId: string; line: string }>("kitbar://log", (e) =>
      handlers.onLogLine(e.payload),
    ),
  ]);
  return () => {
    for (const unlisten of unlisteners) {
      unlisten();
    }
  };
}
