import { Activity, Bug, FolderOpen, Power } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { BootstrapBanner } from "./components/BootstrapBanner";
import { BugReportView } from "./components/BugReportView";
import { DoctorView } from "./components/DoctorView";
import { HeaderBar } from "./components/HeaderBar";
import { SettingsView } from "./components/SettingsView";
import { SystemCard } from "./components/SystemCard";
import { SystemDetailView } from "./components/SystemDetailView";
import {
  isTauriRuntime,
  kitbarApi,
  subscribeDaemonEvents,
  type AppUpdateState,
  type DaemonSnapshot,
  type SystemAction,
} from "./lib/api";

type ViewState =
  | { kind: "main" }
  | { kind: "detail"; systemId: string; initialTab?: "overview" | "releases" }
  | { kind: "doctor" }
  | { kind: "settings" }
  | {
      kind: "bugReport";
      systemId?: string | null;
      errorHint?: string | null;
      returnTo?: Exclude<ViewState, { kind: "bugReport" }>;
    };

const EMPTY_SNAPSHOT: DaemonSnapshot = {
  protocolVersion: 2,
  daemonVersion: "0.1.0",
  team: "Kitbar",
  channel: "stable",
  availableChannels: ["stable", "beta"],
  registryUrl: "http://127.0.0.1:19876/catalog.json",
  kitbarHome: "~/.kitbar",
  binDir: "~/.kitbar/bin",
  keepDaemonOnQuit: false,
  offlineMode: false,
  overall: "busy",
  lastSyncAt: null,
  syncError: null,
  bootstrap: {
    active: true,
    stage: "connect",
    completed: 0,
    total: 1,
    message: "正在连接后台守护进程 kitbard...",
  },
  systems: [],
};

export function App() {
  const [snapshot, setSnapshot] = useState<DaemonSnapshot>(EMPTY_SNAPSHOT);
  const [appUpdate, setAppUpdate] = useState<AppUpdateState | null>(null);
  const [view, setView] = useState<ViewState>({ kind: "main" });
  const [pinned, setPinned] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [busyMap, setBusyMap] = useState<Record<string, boolean>>({});
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [logsBySystem, setLogsBySystem] = useState<Record<string, string[]>>({});

  useEffect(() => {
    if (!isTauriRuntime()) {
      return;
    }

    let cancelled = false;
    kitbarApi
      .getSnapshot()
      .then((snap) => {
        if (!cancelled) setSnapshot(snap);
      })
      .catch((err) => {
        if (!cancelled) setErrorMsg(String(err));
      });

    kitbarApi
      .getAppUpdateState()
      .then((st) => {
        if (!cancelled) setAppUpdate(st);
      })
      .catch(() => {});

    let unlisten: (() => void) | undefined;
    subscribeDaemonEvents({
      onSnapshot: (snap) => {
        if (!cancelled) {
          setSnapshot(snap);
          setErrorMsg(null);
        }
      },
      onBootstrap: (prog) => {
        if (!cancelled) {
          setSnapshot((prev) => ({ ...prev, bootstrap: prog }));
        }
      },
      onLogLine: ({ systemId, line }) => {
        if (!cancelled) {
          setLogsBySystem((prev) => {
            const cur = prev[systemId] ?? [];
            const next = [...cur, line];
            return {
              ...prev,
              [systemId]: next.length > 250 ? next.slice(next.length - 250) : next,
            };
          });
        }
      },
      onAppUpdate: (st) => {
        if (!cancelled) {
          setAppUpdate(st);
        }
      },
      onOpenSettings: () => {
        if (!cancelled) {
          setView({ kind: "settings" });
        }
      },
      onOpenBugReport: () => {
        if (!cancelled) {
          setView((prev) =>
            prev.kind === "bugReport"
              ? prev
              : { kind: "bugReport", returnTo: { kind: "main" } },
          );
        }
      },
    }).then((fn) => {
      unlisten = fn;
    });

    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, []);

  const runSystemOp = useCallback(
    async (systemId: string, fn: () => Promise<DaemonSnapshot>) => {
      setBusyMap((m) => ({ ...m, [systemId]: true }));
      setErrorMsg(null);
      try {
        const next = await fn();
        setSnapshot(next);
      } catch (err) {
        setErrorMsg(String(err));
      } finally {
        setBusyMap((m) => ({ ...m, [systemId]: false }));
      }
    },
    [],
  );

  const handleSync = useCallback(async () => {
    setSyncing(true);
    setErrorMsg(null);
    try {
      const next = await kitbarApi.syncCatalog();
      setSnapshot(next);
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setSyncing(false);
    }
  }, []);

  const handleCheckAppUpdate = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setErrorMsg(null);
    try {
      const next = await kitbarApi.checkAppUpdate();
      setAppUpdate(next);
    } catch (err) {
      setErrorMsg(String(err));
    }
  }, []);

  const handleInstallAppUpdate = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setErrorMsg(null);
    try {
      await kitbarApi.installAppUpdate();
    } catch (err) {
      setErrorMsg(String(err));
    }
  }, []);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        if (view.kind !== "main") {
          setView({ kind: "main" });
        } else if (isTauriRuntime()) {
          void kitbarApi.hidePopover();
        }
        return;
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "r") {
        e.preventDefault();
        void handleSync();
        return;
      }
      if ((e.metaKey || e.ctrlKey) && e.key === ",") {
        e.preventDefault();
        setView({ kind: "settings" });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [view.kind, handleSync]);

  const handleTogglePin = async () => {
    const next = !pinned;
    setPinned(next);
    if (isTauriRuntime()) {
      await kitbarApi.setPinned(next);
    }
  };

  const handleAction = async (action: SystemAction) => {
    if (action.type === "openUrl") {
      await kitbarApi.openExternalUrl(action.target);
    } else if (action.type === "copyText") {
      await navigator.clipboard.writeText(action.target);
    }
  };

  if (view.kind === "detail") {
    const target = snapshot.systems.find((s) => s.id === view.systemId);
    if (!target) {
      setView({ kind: "main" });
      return null;
    }
    return (
      <div className="kb-shell">
        <SystemDetailView
          system={target}
          teamChannel={snapshot.channel}
          initialTab={view.initialTab ?? "overview"}
          liveLogs={logsBySystem[target.id] ?? []}
          busyAction={Boolean(busyMap[target.id])}
          onBack={() => setView({ kind: "main" })}
          onStart={() => runSystemOp(target.id, () => kitbarApi.startSystem(target.id))}
          onStop={() => runSystemOp(target.id, () => kitbarApi.stopSystem(target.id))}
          onRestart={() => runSystemOp(target.id, () => kitbarApi.restartSystem(target.id))}
          onUpgrade={() => runSystemOp(target.id, () => kitbarApi.upgradeSystem(target.id))}
          onRollback={(ver) =>
            runSystemOp(target.id, () => kitbarApi.rollbackSystem(target.id, ver))
          }
          onSwitchBranch={(branch, apply = true) =>
            runSystemOp(target.id, () => kitbarApi.switchBranch(target.id, branch, apply))
          }
          onSwitchVersion={(ver) =>
            runSystemOp(target.id, () => kitbarApi.switchVersion(target.id, ver))
          }
          onAction={handleAction}
          onReportBug={(errorHint) =>
            setView({
              kind: "bugReport",
              systemId: target.id,
              errorHint: errorHint ?? null,
              returnTo: { kind: "detail", systemId: target.id, initialTab: view.initialTab },
            })
          }
        />
      </div>
    );
  }

  if (view.kind === "doctor") {
    return (
      <div className="kb-shell">
        <DoctorView
          onBack={() => setView({ kind: "main" })}
          onReportBug={() =>
            setView({ kind: "bugReport", returnTo: { kind: "doctor" } })
          }
        />
      </div>
    );
  }

  if (view.kind === "settings") {
    return (
      <div className="kb-shell">
        <SettingsView
          snapshot={snapshot}
          appUpdate={appUpdate}
          onBack={() => setView({ kind: "main" })}
          onUpdated={(next) => setSnapshot(next)}
          onCheckAppUpdate={handleCheckAppUpdate}
          onInstallAppUpdate={handleInstallAppUpdate}
          onResetBranch={(systemId) =>
            runSystemOp(systemId, () => kitbarApi.switchBranch(systemId, null, true))
          }
          onReportBug={() =>
            setView({ kind: "bugReport", returnTo: { kind: "settings" } })
          }
        />
      </div>
    );
  }

  if (view.kind === "bugReport") {
    return (
      <div className="kb-shell">
        <BugReportView
          systems={snapshot.systems}
          initialSystemId={view.systemId ?? null}
          initialErrorHint={view.errorHint ?? null}
          onBack={() => setView(view.returnTo ?? { kind: "main" })}
        />
      </div>
    );
  }

  const updatableCount = snapshot.systems.filter((s) => s.updateAvailable).length;
  const belowMinCount = snapshot.systems.filter((s) => s.belowMinSupported).length;

  return (
    <div className="kb-shell">
      <HeaderBar
        team={snapshot.team}
        channel={snapshot.channel}
        overall={snapshot.overall}
        syncing={syncing}
        pinned={pinned}
        onSync={handleSync}
        onTogglePin={handleTogglePin}
        onOpenSettings={() => setView({ kind: "settings" })}
      />

      <main className="flex-1 space-y-2.5 overflow-y-auto px-3 py-2.5">
        <BootstrapBanner
          bootstrap={snapshot.bootstrap}
          offlineMode={snapshot.offlineMode}
          updatableCount={updatableCount}
          belowMinCount={belowMinCount}
          appUpdate={appUpdate}
          onInstallAppUpdate={handleInstallAppUpdate}
        />

        {errorMsg ? (
          <div className="flex items-start justify-between gap-2 rounded-[10px] border border-red-200 bg-red-50/90 px-3 py-2 text-[11.5px] text-red-700">
            <span className="break-all">{errorMsg}</span>
            <div className="flex shrink-0 items-center gap-1">
              <button
                type="button"
                onClick={() =>
                  setView({
                    kind: "bugReport",
                    errorHint: errorMsg,
                    returnTo: { kind: "main" },
                  })
                }
                className="kb-focus inline-flex items-center gap-1 rounded px-1.5 py-0.5 font-semibold text-red-700 hover:bg-red-100"
              >
                <Bug className="h-3 w-3" />
                上报
              </button>
              <button
                type="button"
                onClick={() => setErrorMsg(null)}
                className="kb-focus rounded px-1.5 py-0.5 font-semibold text-red-700 hover:bg-red-100"
              >
                关闭
              </button>
            </div>
          </div>
        ) : null}

        {snapshot.systems.length === 0 ? (
          <div className="kb-card px-4 py-8 text-center">
            <div className="text-[13px] font-semibold text-[#1D1D1F]">
              尚未加载团队系统清单
            </div>
            <p className="mt-1 text-[11.5px] leading-relaxed text-[var(--kb-label-2)]">
              请确认本地或团队 Registry 服务已启动，然后点击右上角同步图标（⌘R）。
            </p>
          </div>
        ) : (
          snapshot.systems.map((sys) => (
            <SystemCard
              key={sys.id}
              system={sys}
              teamChannel={snapshot.channel}
              busyAction={Boolean(busyMap[sys.id])}
              onSelect={() =>
                setView({ kind: "detail", systemId: sys.id, initialTab: "overview" })
              }
              onOpenReleases={() =>
                setView({ kind: "detail", systemId: sys.id, initialTab: "releases" })
              }
              onStart={() => runSystemOp(sys.id, () => kitbarApi.startSystem(sys.id))}
              onStop={() => runSystemOp(sys.id, () => kitbarApi.stopSystem(sys.id))}
              onRestart={() => runSystemOp(sys.id, () => kitbarApi.restartSystem(sys.id))}
              onUpgrade={() => runSystemOp(sys.id, () => kitbarApi.upgradeSystem(sys.id))}
              onAction={handleAction}
            />
          ))
        )}
      </main>

      <footer className="kb-bar flex items-center justify-between border-t border-black/[0.08] px-3 py-2 text-[11.5px]">
        <button
          type="button"
          onClick={() => setView({ kind: "doctor" })}
          className="kb-focus inline-flex h-7 items-center gap-1.5 rounded-lg px-2 font-medium text-[#1D1D1F] transition-colors hover:bg-black/[0.05] active:scale-[0.98]"
        >
          <Activity className="h-3.5 w-3.5 text-[#1E8E3E]" />
          环境体检
        </button>

        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => kitbarApi.openLogsDir(null)}
            className="kb-focus inline-flex h-7 items-center gap-1 rounded-lg px-2 font-medium text-[var(--kb-label-2)] transition-colors hover:bg-black/[0.05] hover:text-[#1D1D1F] active:scale-[0.98]"
          >
            <FolderOpen className="h-3.5 w-3.5" />
            日志
          </button>
          <button
            type="button"
            onClick={() => kitbarApi.quitApp()}
            className="kb-focus inline-flex h-7 items-center gap-1 rounded-lg px-2 font-medium text-[var(--kb-label-2)] transition-colors hover:bg-red-500/10 hover:text-red-600 active:scale-[0.98]"
          >
            <Power className="h-3.5 w-3.5" />
            退出 Kitbar
          </button>
        </div>
      </footer>
    </div>
  );
}
export default App;
