import {
  AlertTriangle,
  ArrowLeft,
  Bug,
  Check,
  ChevronDown,
  ChevronUp,
  Copy,
  ExternalLink,
  FileText,
  FolderOpen,
  GitBranch,
  Globe,
  History,
  Play,
  RotateCcw,
  RotateCw,
  Square,
  Tag,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import {
  kitbarApi,
  type ReleaseEntryView,
  type ReleaseNotesView,
  type SystemAction,
  type SystemStatusView,
} from "../lib/api";

interface SystemDetailViewProps {
  system: SystemStatusView;
  teamChannel: string;
  initialTab?: "overview" | "releases";
  liveLogs: string[];
  busyAction: boolean;
  onBack: () => void;
  onStart: () => void;
  onStop: () => void;
  onRestart: () => void;
  onUpgrade: () => void;
  onRollback: (version: string | null) => void;
  onSwitchBranch: (branch: string | null, apply?: boolean) => void;
  onSwitchVersion: (version: string) => void;
  onAction: (action: SystemAction) => void;
  onReportBug?: (errorHint: string | null) => void;
}

const STABILITY_BADGE: Record<string, { label: string; className: string }> = {
  stable: { label: "稳定", className: "bg-emerald-500/10 text-[#157828] border-emerald-500/20" },
  beta: { label: "体验", className: "bg-violet-500/10 text-violet-800 border-violet-500/20" },
  preview: { label: "预览", className: "bg-sky-500/10 text-sky-800 border-sky-500/20" },
  feature: { label: "特性", className: "bg-amber-500/15 text-amber-900 border-amber-500/25" },
};

function formatReleaseDate(iso: string | null): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

function ReleaseNotesBody({
  notes,
  onOpenUrl,
}: {
  notes: ReleaseNotesView;
  onOpenUrl: (url: string) => void;
}) {
  return (
    <div className="mt-2 space-y-1.5 border-t border-black/[0.06] pt-2 text-[11.5px] text-[var(--kb-label-2)]">
      {notes.summary ? (
        <p className="font-medium text-[#1D1D1F]">{notes.summary}</p>
      ) : null}

      {notes.breakingChanges.length > 0 ? (
        <div className="rounded-lg border border-amber-500/25 bg-amber-50 px-2.5 py-1.5 text-[11px] text-[#7D4500]">
          <div className="flex items-center gap-1 font-semibold">
            <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-[#D97706]" />
            破坏性变更
          </div>
          <ul className="mt-1 list-disc space-y-0.5 pl-4">
            {notes.breakingChanges.map((item, idx) => (
              <li key={idx}>{item}</li>
            ))}
          </ul>
        </div>
      ) : null}

      {notes.highlights.length > 0 ? (
        <ul className="list-disc space-y-0.5 pl-4 text-[11px] text-[var(--kb-label-2)]">
          {notes.highlights.map((item, idx) => (
            <li key={idx}>{item}</li>
          ))}
        </ul>
      ) : null}

      {notes.body ? (
        <p className="whitespace-pre-wrap text-[11px] leading-relaxed text-[var(--kb-label-2)]">
          {notes.body}
        </p>
      ) : null}

      {notes.url ? (
        <button
          type="button"
          onClick={() => onOpenUrl(notes.url!)}
          className="kb-focus inline-flex items-center gap-1 rounded py-0.5 text-[11px] font-medium text-[#0062CE] hover:underline"
        >
          <ExternalLink className="h-3 w-3" />
          查看完整发布说明
        </button>
      ) : null}
    </div>
  );
}

export function SystemDetailView({
  system,
  teamChannel,
  initialTab = "overview",
  liveLogs,
  busyAction,
  onBack,
  onStart,
  onStop,
  onRestart,
  onUpgrade,
  onRollback,
  onSwitchBranch,
  onSwitchVersion,
  onAction,
  onReportBug,
}: SystemDetailViewProps) {
  const [tab, setTab] = useState<"overview" | "releases">(initialTab);
  const [branchFilter, setBranchFilter] = useState<"current" | "all">("current");
  const [expandedVersion, setExpandedVersion] = useState<string | null>(
    system.latestVersion,
  );
  const [initialLogs, setInitialLogs] = useState<string[]>([]);
  const [copied, setCopied] = useState(false);
  const [rollbackTarget, setRollbackTarget] = useState<string>("");
  const logBoxRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab, system.id]);

  useEffect(() => {
    let active = true;
    kitbarApi
      .readLogs(system.id, 150)
      .then((res) => {
        if (active) setInitialLogs(res.lines);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [system.id]);

  const rollbackCandidates = system.availableVersions.filter(
    (v) => v !== system.installedVersion,
  );

  useEffect(() => {
    if (rollbackCandidates.length > 0 && !rollbackCandidates.includes(rollbackTarget)) {
      setRollbackTarget(rollbackCandidates[0]);
    }
  }, [rollbackCandidates, rollbackTarget]);

  const mergedLogs = liveLogs.length > 0 ? liveLogs : initialLogs;

  useEffect(() => {
    if (tab === "overview" && logBoxRef.current) {
      logBoxRef.current.scrollTop = logBoxRef.current.scrollHeight;
    }
  }, [mergedLogs.length, tab]);

  const isDaemon = system.kind === "daemon";
  const isRunning =
    system.state === "running" ||
    system.state === "starting" ||
    system.state === "degraded";
  const openAction = system.actions.find((a) => a.type === "openUrl");

  const filteredReleases: ReleaseEntryView[] =
    branchFilter === "current"
      ? system.releases.filter((r) => r.branch === system.activeBranch)
      : system.releases;

  const hasPendingReleaseTip =
    system.updateAvailable ||
    system.branchSyncNeeded ||
    system.branchOverridden ||
    system.activeBranch !== teamChannel;

  const copyLogs = async () => {
    const text = mergedLogs.join("\n");
    if (!text) return;
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };

  return (
    <div className="flex h-full flex-col">
      <div className="kb-bar flex items-center justify-between border-b border-black/[0.08] px-3 py-2.5">
        <button
          type="button"
          onClick={onBack}
          aria-label="返回系统列表"
          className="kb-focus inline-flex h-7 min-w-0 items-center gap-1 rounded-lg pr-2 text-[13px] font-semibold text-[#1D1D1F] transition-colors hover:bg-black/[0.05] active:scale-95"
        >
          <ArrowLeft className="h-4 w-4 shrink-0 text-[var(--kb-label-2)]" />
          <span className="truncate">{system.name}</span>
        </button>

        <div className="flex shrink-0 items-center gap-1.5">
          {system.updateAvailable || system.branchSyncNeeded ? (
            <button
              type="button"
              disabled={busyAction}
              onClick={onUpgrade}
              className="kb-focus tabular-nums inline-flex h-[26px] items-center rounded-lg bg-[#0071EC] px-2.5 text-[11px] font-medium text-white shadow-sm hover:bg-[#0062CC] active:scale-95 disabled:opacity-50"
            >
              {system.updateAvailable
                ? `升级 v${system.latestVersion}`
                : `切换 v${system.latestVersion}`}
            </button>
          ) : (
            <span className="tabular-nums inline-flex h-[26px] items-center rounded-lg border border-black/[0.08] bg-black/[0.03] px-2 text-[11px] font-medium text-[var(--kb-label-2)]">
              v{system.installedVersion ?? "-"}
            </span>
          )}
          {rollbackCandidates.length > 0 ? (
            <button
              type="button"
              disabled={busyAction}
              onClick={() => onRollback(rollbackTarget || null)}
              title={`回滚到 v${rollbackTarget}`}
              className="kb-focus inline-flex h-[26px] items-center gap-1 rounded-lg border border-black/[0.09] bg-white px-2 text-[11px] font-medium text-[#1D1D1F] hover:bg-black/[0.04] active:scale-95 disabled:opacity-40"
            >
              <History className="h-3 w-3 text-[var(--kb-label-2)]" />
              回滚 v{rollbackTarget}
            </button>
          ) : null}
        </div>
      </div>

      {/* macOS Segmented Control */}
      <div className="border-b border-black/[0.06] bg-white/60 px-3 py-2">
        <div
          role="tablist"
          aria-label="系统详情视图切换"
          className="grid grid-cols-2 rounded-[9px] bg-black/[0.06] p-0.5"
        >
          <button
            type="button"
            role="tab"
            aria-selected={tab === "overview"}
            onClick={() => setTab("overview")}
            className={`kb-focus rounded-[7px] px-2.5 py-1 text-[11.5px] font-medium transition-all ${
              tab === "overview"
                ? "bg-white text-[#1D1D1F] shadow-[0_1px_2px_rgba(0,0,0,0.08)]"
                : "text-[var(--kb-label-2)] hover:text-[#1D1D1F]"
            }`}
          >
            概览与日志
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "releases"}
            onClick={() => setTab("releases")}
            className={`kb-focus inline-flex items-center justify-center gap-1 rounded-[7px] px-2.5 py-1 text-[11.5px] font-medium transition-all ${
              tab === "releases"
                ? "bg-white text-[#1D1D1F] shadow-[0_1px_2px_rgba(0,0,0,0.08)]"
                : "text-[var(--kb-label-2)] hover:text-[#1D1D1F]"
            }`}
          >
            <GitBranch className="h-3 w-3" />
            版本与分支
            {hasPendingReleaseTip ? (
              <span className="h-1.5 w-1.5 rounded-full bg-[#0071EC]" />
            ) : null}
          </button>
        </div>
      </div>

      {tab === "overview" ? (
        <div className="flex flex-1 flex-col gap-2.5 overflow-hidden p-3">
          {/* Apple Grouped 2x2 Metrics */}
          <div className="kb-card grid grid-cols-2 overflow-hidden">
            <div className="border-b border-r border-black/[0.06] px-3 py-2">
              <div className="text-[11px] text-[var(--kb-label-2)]">当前状态</div>
              <div className="mt-0.5 truncate text-[12px] font-semibold text-[#1D1D1F]">
                {system.healthDetail || system.state}
              </div>
            </div>
            <div className="border-b border-black/[0.06] px-3 py-2">
              <div className="text-[11px] text-[var(--kb-label-2)]">
                {isDaemon ? "进程 PID" : system.kind === "cli" ? "PATH 命令" : "共享变量"}
              </div>
              <div className="tabular-nums mt-0.5 truncate text-[12px] font-semibold text-[#1D1D1F]">
                {isDaemon
                  ? system.pid ?? "-"
                  : system.kind === "cli"
                    ? system.shims.join(", ") || "-"
                    : `${system.envKeys.length} 项`}
              </div>
            </div>
            <div className="border-r border-black/[0.06] px-3 py-2">
              <div className="text-[11px] text-[var(--kb-label-2)]">监听端口</div>
              <div className="tabular-nums mt-0.5 truncate text-[12px] font-semibold text-[#1D1D1F]">
                {system.ports.length > 0 ? system.ports.join(", ") : "-"}
              </div>
            </div>
            <div className="px-3 py-2">
              <div className="text-[11px] text-[var(--kb-label-2)]">追踪分支与版本</div>
              <button
                type="button"
                onClick={() => setTab("releases")}
                className="kb-focus tabular-nums mt-0.5 flex w-full items-center gap-1 truncate rounded text-left text-[12px] font-semibold text-[#0062CE] hover:underline"
              >
                <span className="truncate">
                  {system.activeBranch} · v{system.installedVersion ?? "-"}
                </span>
              </button>
            </div>
          </div>

          {system.installedReleaseNotes?.summary ? (
            <button
              type="button"
              onClick={() => {
                setExpandedVersion(system.installedVersion);
                setTab("releases");
              }}
              className="kb-card kb-focus flex items-center justify-between gap-2 px-3 py-2 text-left text-[11.5px] text-[#1D1D1F] transition-colors hover:bg-black/[0.02]"
            >
              <span className="flex min-w-0 items-center gap-1.5">
                <FileText className="h-3.5 w-3.5 shrink-0 text-[#0071EC]" />
                <span className="truncate">{system.installedReleaseNotes.summary}</span>
              </span>
              <span className="shrink-0 text-[11px] font-semibold text-[#0062CE]">
                查看说明
              </span>
            </button>
          ) : null}

          <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-[12px] bg-[#1C1C1E] text-[#F5F5F7] shadow-[0_0_0_1px_rgba(0,0,0,0.12)]">
            <div className="flex items-center justify-between border-b border-white/[0.08] px-3 py-1.5 text-[11px] text-[#AEAEB2]">
              <span>最近输出日志</span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={copyLogs}
                  className="kb-focus inline-flex items-center gap-1 rounded-md bg-white/[0.08] px-2 py-0.5 text-[11px] text-[#F5F5F7] hover:bg-white/[0.15]"
                >
                  {copied ? <Check className="h-3 w-3 text-[#30D158]" /> : <Copy className="h-3 w-3" />}
                  {copied ? "已复制" : "复制"}
                </button>
                <button
                  type="button"
                  onClick={() => kitbarApi.openLogsDir(system.id)}
                  className="kb-focus inline-flex items-center gap-1 rounded-md bg-white/[0.08] px-2 py-0.5 text-[11px] text-[#F5F5F7] hover:bg-white/[0.15]"
                >
                  <FolderOpen className="h-3 w-3" />
                  日志目录
                </button>
                {onReportBug ? (
                  <button
                    type="button"
                    onClick={() => onReportBug(system.lastError)}
                    title="带此系统日志上报 Bug"
                    aria-label="带此系统日志上报 Bug"
                    className="kb-focus inline-flex items-center gap-1 rounded-md bg-white/[0.08] px-1.5 py-0.5 text-[11px] text-[#F5F5F7] hover:bg-white/[0.15]"
                  >
                    <Bug className="h-3 w-3" />
                  </button>
                ) : null}
              </div>
            </div>
            <div
              ref={logBoxRef}
              className="flex-1 overflow-y-auto px-3 py-2 font-mono text-[11px] leading-relaxed text-[#E5E5EA] select-text"
            >
              {mergedLogs.length === 0 ? (
                <div className="text-[#8E8E93]">暂无日志输出（服务启动或运行脚本后将在此实时显示）。</div>
              ) : (
                mergedLogs.map((line, i) => (
                  <div key={i} className="break-all whitespace-pre-wrap">
                    {line}
                  </div>
                ))
              )}
            </div>
          </div>

          <div className="flex items-center gap-2">
            {openAction ? (
              <button
                type="button"
                onClick={() => onAction(openAction)}
                className="kb-focus inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-[10px] bg-[#0071EC] px-3 text-[12px] font-medium text-white shadow-sm hover:bg-[#0062CC] active:scale-[0.98]"
              >
                <Globe className="h-3.5 w-3.5" />
                {openAction.label}
              </button>
            ) : null}

            {isDaemon ? (
              <>
                <button
                  type="button"
                  disabled={busyAction}
                  onClick={onRestart}
                  className="kb-focus inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-[10px] border border-black/[0.1] bg-white px-3 text-[12px] font-medium text-[#1D1D1F] shadow-sm hover:bg-black/[0.03] active:scale-[0.98] disabled:opacity-40"
                >
                  <RotateCw className="h-3.5 w-3.5" />
                  重启
                </button>
                {isRunning ? (
                  <button
                    type="button"
                    disabled={busyAction}
                    onClick={onStop}
                    className="kb-focus inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-[10px] border border-black/[0.1] bg-white px-3 text-[12px] font-medium text-[#1D1D1F] shadow-sm hover:bg-black/[0.03] active:scale-[0.98] disabled:opacity-40"
                  >
                    <Square className="h-3.5 w-3.5" />
                    停止
                  </button>
                ) : (
                  <button
                    type="button"
                    disabled={busyAction}
                    onClick={onStart}
                    className="kb-focus inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-[10px] bg-[#1E8E3E] px-3 text-[12px] font-medium text-white shadow-sm hover:bg-[#177432] active:scale-[0.98] disabled:opacity-40"
                  >
                    <Play className="h-3.5 w-3.5" />
                    启动
                  </button>
                )}
              </>
            ) : null}
          </div>
        </div>
      ) : (
        <div className="flex-1 space-y-3 overflow-y-auto p-3">
          <div className="kb-card p-3">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5 text-[12px] font-semibold text-[#1D1D1F]">
                <GitBranch className="h-3.5 w-3.5 text-[#0071EC]" />
                发布分支追踪
              </div>
              {system.branchOverridden ? (
                <button
                  type="button"
                  disabled={busyAction}
                  onClick={() => onSwitchBranch(null, true)}
                  className="kb-focus inline-flex items-center gap-1 rounded-lg border border-black/[0.09] bg-black/[0.03] px-2 py-0.5 text-[11px] font-medium text-[#1D1D1F] hover:bg-black/[0.06] disabled:opacity-40"
                >
                  <RotateCcw className="h-3 w-3" />
                  恢复默认 ({teamChannel})
                </button>
              ) : (
                <span className="text-[11px] text-[var(--kb-label-2)]">
                  跟随团队通道 ({teamChannel})
                </span>
              )}
            </div>

            <div className="mt-2.5 space-y-1.5">
              {system.branches.map((br) => {
                const stBadge = STABILITY_BADGE[br.stability] ?? {
                  label: br.stability,
                  className: "bg-black/[0.04] text-[var(--kb-label-2)] border-black/[0.08]",
                };
                return (
                  <button
                    key={br.name}
                    type="button"
                    disabled={busyAction}
                    onClick={() => onSwitchBranch(br.name, true)}
                    className={`kb-focus flex w-full items-center justify-between gap-2 rounded-[10px] border px-2.5 py-2 text-left transition-colors active:scale-[0.99] disabled:opacity-50 ${
                      br.isActive
                        ? "border-[#007AFF] bg-[#007AFF]/[0.07]"
                        : "border-black/[0.08] bg-white hover:border-black/[0.15] hover:bg-black/[0.02]"
                    }`}
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate text-[12px] font-semibold text-[#1D1D1F]">
                          {br.name}
                        </span>
                        <span
                          className={`rounded-md border px-1.5 py-0 text-[11px] font-medium ${stBadge.className}`}
                        >
                          {br.label || stBadge.label}
                        </span>
                        {br.isDefault ? (
                          <span className="rounded-md bg-black/[0.055] px-1.5 py-0 text-[11px] text-[var(--kb-label-2)]">
                            默认
                          </span>
                        ) : null}
                      </div>
                      {br.description ? (
                        <p className="mt-0.5 truncate text-[11px] text-[var(--kb-label-2)]">
                          {br.description}
                        </p>
                      ) : null}
                    </div>
                    <div className="flex shrink-0 items-center gap-1.5">
                      <span className="tabular-nums font-mono text-[11.5px] font-medium text-[#1D1D1F]">
                        v{br.latestVersion}
                      </span>
                      {br.isActive ? (
                        <Check className="h-3.5 w-3.5 text-[#0071EC]" />
                      ) : null}
                    </div>
                  </button>
                );
              })}
            </div>
          </div>

          <div className="space-y-2">
            <div className="flex items-center justify-between px-0.5">
              <div className="flex items-center gap-1.5 text-[11.5px] font-semibold text-[#1D1D1F]">
                <Tag className="h-3.5 w-3.5 text-[var(--kb-label-2)]" />
                版本记录与更新日志
              </div>
              <div className="inline-flex rounded-[8px] bg-black/[0.06] p-0.5 text-[11px]">
                <button
                  type="button"
                  onClick={() => setBranchFilter("current")}
                  className={`kb-focus rounded-[6px] px-2 py-0.5 font-medium transition-all ${
                    branchFilter === "current"
                      ? "bg-white text-[#1D1D1F] shadow-sm"
                      : "text-[var(--kb-label-2)] hover:text-[#1D1D1F]"
                  }`}
                >
                  当前分支
                </button>
                <button
                  type="button"
                  onClick={() => setBranchFilter("all")}
                  className={`kb-focus rounded-[6px] px-2 py-0.5 font-medium transition-all ${
                    branchFilter === "all"
                      ? "bg-white text-[#1D1D1F] shadow-sm"
                      : "text-[var(--kb-label-2)] hover:text-[#1D1D1F]"
                  }`}
                >
                  全部分支
                </button>
              </div>
            </div>

            {filteredReleases.length === 0 ? (
              <div className="kb-card px-3 py-5 text-center text-[11.5px] text-[var(--kb-label-2)]">
                当前筛选下暂无发布版本记录。
              </div>
            ) : (
              filteredReleases.map((rel) => {
                const isExpanded =
                  expandedVersion === rel.version ||
                  (expandedVersion === null && rel.isInstalled);
                const dateStr = formatReleaseDate(rel.publishedAt);
                return (
                  <div
                    key={rel.version}
                    className={`kb-card p-3 ${
                      rel.isInstalled ? "ring-1 ring-[#28CD41]/60" : ""
                    }`}
                  >
                    <div className="flex items-start justify-between gap-2">
                      <button
                        type="button"
                        onClick={() =>
                          setExpandedVersion(isExpanded ? "" : rel.version)
                        }
                        className="kb-focus min-w-0 flex-1 rounded text-left"
                      >
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="tabular-nums font-mono text-[12px] font-semibold text-[#1D1D1F]">
                            v{rel.version}
                          </span>
                          <span className="rounded-md bg-black/[0.055] px-1.5 py-0 text-[11px] font-medium text-[var(--kb-label-2)]">
                            {rel.branch}
                          </span>
                          {rel.isInstalled ? (
                            <span className="rounded-md bg-emerald-500/12 px-1.5 py-0 text-[11px] font-semibold text-[#157828]">
                              当前运行
                            </span>
                          ) : rel.isCached ? (
                            <span className="rounded-md bg-black/[0.055] px-1.5 py-0 text-[11px] text-[var(--kb-label-2)]">
                              已缓存
                            </span>
                          ) : null}
                          {rel.isLatestOnBranch ? (
                            <span className="rounded-md bg-[#007AFF]/10 px-1.5 py-0 text-[11px] font-medium text-[#0062CE]">
                              分支最新
                            </span>
                          ) : null}
                          {rel.yanked ? (
                            <span className="rounded-md bg-red-500/10 px-1.5 py-0 text-[11px] font-semibold text-[#C5221F]">
                              已撤回
                            </span>
                          ) : null}
                        </div>
                        <div className="mt-1 flex items-center gap-1 text-[11px] text-[var(--kb-label-2)]">
                          {dateStr ? <span>{dateStr}</span> : null}
                          {rel.releaseNotes?.summary && !isExpanded ? (
                            <span className="truncate">
                              {dateStr ? "· " : ""}
                              {rel.releaseNotes.summary}
                            </span>
                          ) : null}
                        </div>
                      </button>

                      <div className="flex shrink-0 items-center gap-1">
                        {!rel.isInstalled ? (
                          <button
                            type="button"
                            disabled={busyAction}
                            onClick={() => onSwitchVersion(rel.version)}
                            className="kb-focus inline-flex h-[26px] items-center rounded-lg border border-[#007AFF]/25 bg-[#007AFF]/[0.08] px-2 text-[11px] font-medium text-[#0062CE] hover:bg-[#007AFF]/[0.15] active:scale-95 disabled:opacity-40"
                          >
                            {rel.isCached ? "切换" : "安装并切换"}
                          </button>
                        ) : null}
                        {rel.releaseNotes ? (
                          <button
                            type="button"
                            onClick={() =>
                              setExpandedVersion(isExpanded ? "" : rel.version)
                            }
                            aria-label="展开或收起更新日志"
                            className="kb-focus inline-flex h-[26px] w-[26px] items-center justify-center rounded-lg text-[var(--kb-label-2)] hover:bg-black/[0.06] hover:text-[#1D1D1F]"
                          >
                            {isExpanded ? (
                              <ChevronUp className="h-3.5 w-3.5" />
                            ) : (
                              <ChevronDown className="h-3.5 w-3.5" />
                            )}
                          </button>
                        ) : null}
                      </div>
                    </div>

                    {isExpanded && rel.releaseNotes ? (
                      <ReleaseNotesBody
                        notes={rel.releaseNotes}
                        onOpenUrl={(url) => kitbarApi.openExternalUrl(url)}
                      />
                    ) : null}
                  </div>
                );
              })
            )}
          </div>
        </div>
      )}
    </div>
  );
}
