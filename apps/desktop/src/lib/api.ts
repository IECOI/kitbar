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

export type AppUpdateStatus =
  | "idle"
  | "checking"
  | "upToDate"
  | "available"
  | "downloading"
  | "installing"
  | "unconfigured"
  | "error";

export interface AppUpdateState {
  currentVersion: string;
  status: AppUpdateStatus;
  latestVersion: string | null;
  releaseNotes: string | null;
  publishedAt: string | null;
  downloadedBytes: number;
  totalBytes: number | null;
  message: string | null;
  checkedAt: string | null;
}

export interface BugReportRequest {
  title: string;
  steps: string;
  expectedActual: string;
  includeDiagnostics: boolean;
  includeDaemonLogs: boolean;
  systemId: string | null;
  errorHint: string | null;
}

export interface BugReportContext {
  platform: string;
  platformMatchesTemplate: boolean;
  os: string;
  arch: string;
  appVersion: string;
  daemonVersion: string | null;
  repoUrl: string;
  hasDaemonLogs: boolean;
}

export interface BugReportBundle {
  issueUrl: string;
  fullMarkdown: string;
  logsSection: string;
  truncatedForUrl: boolean;
  redactedCount: number;
  platform: string;
  appVersion: string;
}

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
  getBugReportContext: () => invoke<BugReportContext>("get_bug_report_context"),
  prepareBugReport: (request: BugReportRequest) =>
    invoke<BugReportBundle>("prepare_bug_report", { request }),
  openBugReport: (request: BugReportRequest) =>
    invoke<BugReportBundle>("open_bug_report", { request }),
  getAppUpdateState: () => invoke<AppUpdateState>("get_app_update_state"),
  checkAppUpdate: () => invoke<AppUpdateState>("check_app_update"),
  installAppUpdate: () => invoke<void>("install_app_update"),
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
  onAppUpdate?: (state: AppUpdateState) => void;
  onOpenSettings?: () => void;
  onOpenBugReport?: () => void;
}): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  const promises: Promise<UnlistenFn>[] = [
    listen<DaemonSnapshot>("kitbar://snapshot", (e) =>
      handlers.onSnapshot(e.payload),
    ),
    listen<BootstrapProgress>("kitbar://bootstrap", (e) =>
      handlers.onBootstrap(e.payload),
    ),
    listen<{ systemId: string; line: string }>("kitbar://log", (e) =>
      handlers.onLogLine(e.payload),
    ),
  ];
  if (handlers.onAppUpdate) {
    const cb = handlers.onAppUpdate;
    promises.push(listen<AppUpdateState>("kitbar://app-update", (e) => cb(e.payload)));
  }
  if (handlers.onOpenSettings) {
    const cb = handlers.onOpenSettings;
    promises.push(listen<void>("kitbar://open-settings", () => cb()));
  }
  if (handlers.onOpenBugReport) {
    const cb = handlers.onOpenBugReport;
    promises.push(listen<void>("kitbar://open-bug-report", () => cb()));
  }
  const unlisteners = await Promise.all(promises);
  return () => {
    for (const unlisten of unlisteners) {
      unlisten();
    }
  };
}
