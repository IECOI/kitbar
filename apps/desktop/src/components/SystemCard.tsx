import {
  Check,
  ChevronRight,
  Copy,
  FileText,
  GitBranch,
  Globe,
  Play,
  RotateCw,
  Square,
  Terminal,
  Wrench,
} from "lucide-react";
import { useState } from "react";
import type { SystemAction, SystemRunState, SystemStatusView } from "../lib/api";

interface SystemCardProps {
  system: SystemStatusView;
  teamChannel: string;
  busyAction: boolean;
  onSelect: () => void;
  onOpenReleases: () => void;
  onStart: () => void;
  onStop: () => void;
  onRestart: () => void;
  onUpgrade: () => void;
  onAction: (action: SystemAction) => void;
}

const STATE_BADGE: Record<SystemRunState, { dot: string; label: string }> = {
  running: { dot: "bg-[#28CD41]", label: "运行中" },
  ready: { dot: "bg-[#28CD41]", label: "已就绪" },
  starting: { dot: "bg-[#007AFF] animate-pulse", label: "启动中" },
  installing: { dot: "bg-[#007AFF] animate-pulse", label: "安装中" },
  updating: { dot: "bg-[#007AFF] animate-pulse", label: "升级中" },
  degraded: { dot: "bg-[#FF9500]", label: "降级" },
  stopped: { dot: "bg-[#8E8E93]", label: "已停止" },
  notInstalled: { dot: "bg-[#C7C7CC]", label: "未安装" },
  error: { dot: "bg-[#FF3B30]", label: "异常" },
};

function formatUptime(secs: bigint | number | null): string {
  if (secs === null || secs === undefined) return "";
  const total = Number(secs);
  if (total < 60) return `${total}s`;
  if (total < 3600) return `${Math.floor(total / 60)}m`;
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  return `${h}h ${m}m`;
}

export function SystemCard({
  system,
  teamChannel,
  busyAction,
  onSelect,
  onOpenReleases,
  onStart,
  onStop,
  onRestart,
  onUpgrade,
  onAction,
}: SystemCardProps) {
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const badge = STATE_BADGE[system.state];
  const isDaemon = system.kind === "daemon";
  const isRunning =
    system.state === "running" ||
    system.state === "starting" ||
    system.state === "degraded";
  const primaryAction = system.actions[0];
  const showBranchBadge =
    system.activeBranch !== teamChannel || system.branchOverridden;
  const hasActionableTarget =
    system.updateAvailable || system.branchSyncNeeded;
  const latestNotesSummary = system.latestReleaseNotes?.summary;
  const hasBreaking =
    (system.latestReleaseNotes?.breakingChanges.length ?? 0) > 0;

  const handleActionClick = (e: React.MouseEvent, action: SystemAction) => {
    e.stopPropagation();
    onAction(action);
    if (action.type === "copyText") {
      setCopiedId(action.id);
      setTimeout(() => setCopiedId(null), 1500);
    }
  };

  let subtitle = system.description;
  if (system.lastError) {
    subtitle = system.lastError;
  } else if (isDaemon) {
    const parts: string[] = [];
    if (system.ports.length > 0) {
      parts.push(`:${system.ports.join(",")}`);
    }
    const up = formatUptime(system.uptimeSecs);
    if (isRunning && up) {
      parts.push(`运行 ${up}`);
    } else if (system.healthDetail) {
      parts.push(system.healthDetail);
    } else {
      parts.push(badge.label);
    }
    subtitle = parts.join(" · ");
  } else if (system.kind === "cli") {
    subtitle =
      system.shims.length > 0
        ? `PATH 命令: ${system.shims.join(", ")}`
        : "CLI 工具未安装";
  } else {
    subtitle =
      system.envKeys.length > 0
        ? `底座就绪 · ${system.envKeys.length} 项共享环境变量`
        : "团队底座环境";
  }

  return (
    <div
      role="button"
      tabIndex={0}
      onClick={onSelect}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onSelect();
        }
      }}
      className="kb-card kb-focus group cursor-pointer px-3 py-2.5 transition-shadow hover:shadow-[0_0_0_1px_rgba(0,0,0,0.12),0_2px_6px_rgba(0,0,0,0.05)]"
    >
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <span className={`h-2 w-2 shrink-0 rounded-full ${badge.dot}`} />
          <span className="truncate text-[13px] font-semibold text-[#1D1D1F]">
            {system.name}
          </span>
          {system.kind === "cli" ? (
            <span className="inline-flex shrink-0 items-center gap-0.5 rounded-md bg-teal-500/10 px-1.5 py-0.5 text-[11px] font-medium leading-none text-teal-800">
              <Terminal className="h-2.5 w-2.5" />
              CLI
            </span>
          ) : system.kind === "runtime" ? (
            <span className="inline-flex shrink-0 items-center gap-0.5 rounded-md bg-indigo-500/10 px-1.5 py-0.5 text-[11px] font-medium leading-none text-indigo-800">
              <Wrench className="h-2.5 w-2.5" />
              底座
            </span>
          ) : null}
          {system.devOverride ? (
            <span className="shrink-0 rounded-md bg-amber-500/15 px-1.5 py-0.5 text-[11px] font-semibold leading-none text-amber-900">
              DEV
            </span>
          ) : null}
          {showBranchBadge ? (
            <span
              title={`当前追踪分支: ${system.activeBranch}`}
              className={`inline-flex max-w-[82px] shrink-0 items-center gap-0.5 truncate rounded-md px-1.5 py-0.5 text-[11px] font-medium leading-none ${
                system.activeBranch === "stable"
                  ? "bg-black/[0.055] text-[var(--kb-label-2)]"
                  : "bg-violet-500/10 text-violet-800"
              }`}
            >
              <GitBranch className="h-2.5 w-2.5 shrink-0" />
              <span className="truncate">{system.activeBranch}</span>
            </span>
          ) : null}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          {hasActionableTarget ? (
            <button
              type="button"
              disabled={busyAction}
              onClick={(e) => {
                e.stopPropagation();
                onUpgrade();
              }}
              className="kb-focus tabular-nums rounded-full bg-[#0071EC] px-2.5 py-0.5 text-[11px] font-medium text-white shadow-sm transition-colors hover:bg-[#0062CC] active:scale-95 disabled:opacity-50"
            >
              {system.updateAvailable
                ? `升级 v${system.latestVersion}`
                : `切换 v${system.latestVersion}`}
            </button>
          ) : (
            <span className="tabular-nums text-[11.5px] font-medium text-[var(--kb-label-2)]">
              {system.installedVersion ? `v${system.installedVersion}` : `v${system.latestVersion}`}
            </span>
          )}
          <ChevronRight className="h-3.5 w-3.5 text-black/25 transition-transform group-hover:translate-x-0.5 group-hover:text-black/45" />
        </div>
      </div>

      <div className="mt-2 flex items-center justify-between gap-2">
        <p
          className={`min-w-0 truncate text-[11.5px] ${
            system.lastError ? "font-medium text-[#C5221F]" : "text-[var(--kb-label-2)]"
          }`}
          title={subtitle}
        >
          {subtitle}
        </p>

        <div className="flex shrink-0 items-center gap-1.5">
          {isDaemon ? (
            <>
              {isRunning ? (
                <button
                  type="button"
                  disabled={busyAction}
                  aria-label={`停止 ${system.name}`}
                  title="停止服务"
                  onClick={(e) => {
                    e.stopPropagation();
                    onStop();
                  }}
                  className="kb-focus inline-flex h-[26px] w-[26px] items-center justify-center rounded-lg border border-black/[0.09] bg-black/[0.03] text-[#1D1D1F] transition-colors hover:bg-black/[0.07] active:scale-95 disabled:opacity-40"
                >
                  <Square className="h-3 w-3" />
                </button>
              ) : (
                <button
                  type="button"
                  disabled={busyAction}
                  aria-label={`启动 ${system.name}`}
                  title="启动服务"
                  onClick={(e) => {
                    e.stopPropagation();
                    onStart();
                  }}
                  className="kb-focus inline-flex h-[26px] w-[26px] items-center justify-center rounded-lg border border-emerald-600/20 bg-emerald-500/10 text-[#157828] transition-colors hover:bg-emerald-500/20 active:scale-95 disabled:opacity-40"
                >
                  <Play className="h-3 w-3" />
                </button>
              )}
              <button
                type="button"
                disabled={busyAction}
                aria-label={`重启 ${system.name}`}
                title="重启服务"
                onClick={(e) => {
                  e.stopPropagation();
                  onRestart();
                }}
                className="kb-focus inline-flex h-[26px] w-[26px] items-center justify-center rounded-lg border border-black/[0.09] bg-black/[0.03] text-[#1D1D1F] transition-colors hover:bg-black/[0.07] active:scale-95 disabled:opacity-40"
              >
                <RotateCw className="h-3 w-3" />
              </button>
            </>
          ) : system.state === "notInstalled" ? (
            <button
              type="button"
              disabled={busyAction}
              onClick={(e) => {
                e.stopPropagation();
                onStart();
              }}
              className="kb-focus inline-flex h-[26px] items-center rounded-lg bg-[#0071EC] px-2.5 text-[11px] font-medium text-white hover:bg-[#0062CC] active:scale-95"
            >
              安装
            </button>
          ) : null}

          {primaryAction ? (
            <button
              type="button"
              onClick={(e) => handleActionClick(e, primaryAction)}
              className="kb-focus inline-flex h-[26px] items-center gap-1 rounded-lg border border-black/[0.09] bg-white px-2 text-[11px] font-medium text-[#1D1D1F] transition-colors hover:bg-black/[0.04] active:scale-95"
            >
              {primaryAction.type === "openUrl" ? (
                <Globe className="h-3 w-3 text-[#0071EC]" />
              ) : copiedId === primaryAction.id ? (
                <Check className="h-3 w-3 text-[#157828]" />
              ) : (
                <Copy className="h-3 w-3 text-[var(--kb-label-2)]" />
              )}
              {copiedId === primaryAction.id ? "已复制" : primaryAction.label}
            </button>
          ) : null}
        </div>
      </div>

      {hasActionableTarget && latestNotesSummary ? (
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            onOpenReleases();
          }}
          className="kb-focus mt-2 flex w-full items-center justify-between gap-2 rounded-lg bg-[#007AFF]/[0.07] px-2.5 py-1.5 text-left text-[11px] text-[#0062CE] transition-colors hover:bg-[#007AFF]/[0.12]"
        >
          <span className="flex min-w-0 items-center gap-1.5">
            <FileText className="h-3 w-3 shrink-0" />
            <span className="truncate">{latestNotesSummary}</span>
          </span>
          <span className="shrink-0 font-semibold">
            {hasBreaking ? "含破坏性变更 · 详情" : "更新说明"}
          </span>
        </button>
      ) : null}
    </div>
  );
}
