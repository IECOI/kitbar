import { AlertTriangle, ArrowUpCircle, Loader2 } from "lucide-react";
import type { BootstrapProgress } from "../lib/api";

interface BootstrapBannerProps {
  bootstrap: BootstrapProgress;
  offlineMode: boolean;
  updatableCount: number;
  belowMinCount: number;
}

export function BootstrapBanner({
  bootstrap,
  offlineMode,
  updatableCount,
  belowMinCount,
}: BootstrapBannerProps) {
  if (bootstrap.active) {
    const pct =
      bootstrap.total > 0
        ? Math.min(100, Math.round((bootstrap.completed / bootstrap.total) * 100))
        : 35;

    return (
      <div className="rounded-[10px] border border-[#007AFF]/20 bg-[#007AFF]/[0.08] px-3 py-2">
        <div className="flex items-center justify-between text-[11.5px] font-medium text-[#0062CE]">
          <span className="inline-flex items-center gap-1.5 truncate">
            <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-[#0071EC]" />
            <span className="truncate">{bootstrap.message}</span>
          </span>
          {bootstrap.total > 0 ? (
            <span className="tabular-nums shrink-0 pl-2 text-[#0062CE]">
              {bootstrap.completed}/{bootstrap.total}
            </span>
          ) : null}
        </div>
        <div className="mt-1.5 h-1.5 w-full overflow-hidden rounded-full bg-[#007AFF]/15">
          <div
            className="h-full rounded-full bg-[#0071EC] transition-all duration-300"
            style={{ width: `${pct}%` }}
          />
        </div>
      </div>
    );
  }

  if (offlineMode) {
    return (
      <div className="flex items-center gap-2 rounded-[10px] border border-amber-500/25 bg-amber-50 px-3 py-2 text-[11.5px] font-medium text-[#8C4D00]">
        <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-[#D97706]" />
        <span className="truncate">当前处于离线缓存模式，已安装系统可正常使用</span>
      </div>
    );
  }

  if (belowMinCount > 0) {
    return (
      <div className="flex items-center gap-2 rounded-[10px] border border-amber-500/25 bg-amber-50 px-3 py-2 text-[11.5px] font-medium text-[#8C4D00]">
        <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-[#D97706]" />
        <span>有 {belowMinCount} 个系统低于团队最低兼容版本，建议立即升级</span>
      </div>
    );
  }

  if (updatableCount > 0) {
    return (
      <div className="flex items-center gap-2 rounded-[10px] border border-[#007AFF]/20 bg-[#007AFF]/[0.07] px-3 py-2 text-[11.5px] font-medium text-[#0062CE]">
        <ArrowUpCircle className="h-3.5 w-3.5 shrink-0 text-[#0071EC]" />
        <span>发现 {updatableCount} 个系统更新（免 Git · 来自团队 Registry）</span>
      </div>
    );
  }

  return null;
}
