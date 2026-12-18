import { Pin, RefreshCw, Settings } from "lucide-react";
import type { OverallHealth } from "../lib/api";

interface HeaderBarProps {
  team: string;
  channel: string;
  overall: OverallHealth;
  syncing: boolean;
  pinned: boolean;
  onSync: () => void;
  onTogglePin: () => void;
  onOpenSettings: () => void;
}

const HEALTH_META: Record<
  OverallHealth,
  { label: string; dotClass: string; textClass: string }
> = {
  healthy: {
    label: "全部就绪",
    dotClass: "bg-[#28CD41]",
    textClass: "text-[#157828]",
  },
  busy: {
    label: "准备中",
    dotClass: "bg-[#007AFF] animate-pulse",
    textClass: "text-[#0062CE]",
  },
  warning: {
    label: "待关注",
    dotClass: "bg-[#FF9500]",
    textClass: "text-[#9A5600]",
  },
  error: {
    label: "存在异常",
    dotClass: "bg-[#FF3B30]",
    textClass: "text-[#C5221F]",
  },
};

export function HeaderBar({
  team,
  channel,
  overall,
  syncing,
  pinned,
  onSync,
  onTogglePin,
  onOpenSettings,
}: HeaderBarProps) {
  const meta = HEALTH_META[overall];

  return (
    <header className="kb-bar flex items-center justify-between border-b border-black/[0.08] px-3.5 py-2.5">
      <div className="min-w-0">
        <div className="flex items-center gap-1.5">
          <span className="truncate text-[13px] font-semibold leading-tight text-[#1D1D1F]">
            {team}
          </span>
          <span className="shrink-0 rounded-md bg-black/[0.055] px-1.5 py-0.5 text-[11px] font-medium leading-none text-[var(--kb-label-2)]">
            {channel}
          </span>
        </div>
        <div
          className={`mt-1 inline-flex items-center gap-1.5 text-[11px] font-medium leading-none ${meta.textClass}`}
        >
          <span className={`h-2 w-2 rounded-full ${meta.dotClass}`} />
          <span>{meta.label}</span>
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-1">
        <button
          type="button"
          onClick={onSync}
          disabled={syncing}
          aria-label="立即同步团队清单"
          title="立即同步团队清单 (⌘R)"
          className="kb-focus inline-flex h-7 w-7 items-center justify-center rounded-lg text-[var(--kb-label-2)] transition-colors hover:bg-black/[0.06] hover:text-[#1D1D1F] active:scale-95 disabled:opacity-45"
        >
          <RefreshCw
            className={`h-3.5 w-3.5 ${syncing ? "animate-spin text-[#0071EC]" : ""}`}
          />
        </button>
        <button
          type="button"
          onClick={onTogglePin}
          aria-label={pinned ? "取消固定弹窗" : "固定弹窗"}
          aria-pressed={pinned}
          title={pinned ? "取消固定窗口" : "固定弹窗不自动收起"}
          className={`kb-focus inline-flex h-7 w-7 items-center justify-center rounded-lg transition-colors active:scale-95 ${
            pinned
              ? "bg-[#007AFF]/12 text-[#0062CE]"
              : "text-[var(--kb-label-2)] hover:bg-black/[0.06] hover:text-[#1D1D1F]"
          }`}
        >
          <Pin className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={onOpenSettings}
          aria-label="偏好设置"
          title="偏好设置 (⌘,)"
          className="kb-focus inline-flex h-7 w-7 items-center justify-center rounded-lg text-[var(--kb-label-2)] transition-colors hover:bg-black/[0.06] hover:text-[#1D1D1F] active:scale-95"
        >
          <Settings className="h-3.5 w-3.5" />
        </button>
      </div>
    </header>
  );
}
