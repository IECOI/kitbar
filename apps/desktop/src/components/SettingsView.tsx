import { ArrowLeft, FolderOpen, GitBranch, RotateCcw, Save } from "lucide-react";
import { useState } from "react";
import { kitbarApi, type DaemonSnapshot } from "../lib/api";

interface SettingsViewProps {
  snapshot: DaemonSnapshot;
  onBack: () => void;
  onUpdated: (next: DaemonSnapshot) => void;
  onResetBranch?: (systemId: string) => void;
}

const CHANNEL_LABEL: Record<string, string> = {
  stable: "Stable（团队稳定版）",
  beta: "Beta（先行体验版）",
  nightly: "Nightly（每日构建预览）",
  canary: "Canary（金丝雀灰度版）",
};

export function SettingsView({
  snapshot,
  onBack,
  onUpdated,
  onResetBranch,
}: SettingsViewProps) {
  const [registryUrl, setRegistryUrl] = useState(snapshot.registryUrl);
  const [channel, setChannel] = useState(snapshot.channel);
  const [keepDaemon, setKeepDaemon] = useState(snapshot.keepDaemonOnQuit);
  const [saving, setSaving] = useState(false);

  const channelOptions = snapshot.availableChannels.includes(channel)
    ? snapshot.availableChannels
    : [...snapshot.availableChannels, channel];
  const overriddenSystems = snapshot.systems.filter((s) => s.branchOverridden);

  const handleSave = async () => {
    setSaving(true);
    try {
      const next = await kitbarApi.updateSettings({
        registryUrl,
        channel,
        keepDaemonOnQuit: keepDaemon,
      });
      onUpdated(next);
      onBack();
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="flex h-full flex-col">
      <div className="kb-bar flex items-center justify-between border-b border-black/[0.08] px-3 py-2.5">
        <button
          type="button"
          onClick={onBack}
          aria-label="返回系统列表"
          className="kb-focus inline-flex h-7 items-center gap-1 rounded-lg pr-2 text-[13px] font-semibold text-[#1D1D1F] transition-colors hover:bg-black/[0.05] active:scale-95"
        >
          <ArrowLeft className="h-4 w-4 text-[var(--kb-label-2)]" />
          偏好设置
        </button>
        <button
          type="button"
          disabled={saving}
          onClick={handleSave}
          className="kb-focus inline-flex h-7 items-center gap-1 rounded-lg bg-[#0071EC] px-2.5 text-[11.5px] font-medium text-white shadow-sm hover:bg-[#0062CC] active:scale-95 disabled:opacity-50"
        >
          <Save className="h-3.5 w-3.5" />
          保存并同步
        </button>
      </div>

      <div className="flex-1 space-y-3 overflow-y-auto p-3">
        <div className="kb-card p-3">
          <label
            htmlFor="kitbar-registry-url"
            className="block text-[11.5px] font-semibold text-[#1D1D1F]"
          >
            团队 Registry 清单地址（免 Git）
          </label>
          <input
            id="kitbar-registry-url"
            type="url"
            value={registryUrl}
            onChange={(e) => setRegistryUrl(e.target.value)}
            className="kb-focus mt-1.5 w-full rounded-lg border border-black/[0.1] bg-black/[0.03] px-2.5 py-1.5 font-mono text-[11.5px] text-[#1D1D1F] focus:border-[#007AFF] focus:bg-white focus:outline-none"
          />

          <label
            htmlFor="kitbar-channel-select"
            className="mt-3 block text-[11.5px] font-semibold text-[#1D1D1F]"
          >
            团队默认发布通道 / 分支
          </label>
          <select
            id="kitbar-channel-select"
            value={channel}
            onChange={(e) => setChannel(e.target.value)}
            className="kb-focus mt-1.5 w-full rounded-lg border border-black/[0.1] bg-black/[0.03] px-2.5 py-1.5 text-[12px] text-[#1D1D1F] focus:border-[#007AFF] focus:bg-white focus:outline-none"
          >
            {channelOptions.map((ch) => (
              <option key={ch} value={ch}>
                {CHANNEL_LABEL[ch] ?? ch}
              </option>
            ))}
          </select>
        </div>

        {overriddenSystems.length > 0 ? (
          <div className="kb-card p-3">
            <div className="flex items-center gap-1.5 text-[11.5px] font-semibold text-[#1D1D1F]">
              <GitBranch className="h-3.5 w-3.5 text-violet-700" />
              单系统分支覆盖
            </div>
            <p className="mt-0.5 text-[11px] text-[var(--kb-label-2)]">
              以下系统已单独锁定分支，不随全局通道切换而改变：
            </p>
            <div className="mt-2 space-y-1.5">
              {overriddenSystems.map((sys) => (
                <div
                  key={sys.id}
                  className="flex items-center justify-between gap-2 rounded-lg border border-black/[0.06] bg-black/[0.025] px-2.5 py-1.5 text-[11.5px]"
                >
                  <div className="min-w-0 truncate">
                    <span className="font-medium text-[#1D1D1F]">{sys.name}</span>
                    <span className="ml-1.5 rounded-md bg-violet-500/12 px-1.5 py-0.5 text-[11px] font-medium text-violet-800">
                      {sys.activeBranch}
                    </span>
                  </div>
                  {onResetBranch ? (
                    <button
                      type="button"
                      onClick={() => onResetBranch(sys.id)}
                      className="kb-focus inline-flex shrink-0 items-center gap-1 rounded-md border border-black/[0.09] bg-white px-2 py-0.5 text-[11px] font-medium text-[#1D1D1F] hover:bg-black/[0.04]"
                    >
                      <RotateCcw className="h-3 w-3" />
                      恢复默认
                    </button>
                  ) : null}
                </div>
              ))}
            </div>
          </div>
        ) : null}

        <div className="kb-card p-3">
          <div className="flex items-start justify-between gap-3">
            <div>
              <div className="text-[12px] font-semibold text-[#1D1D1F]">
                退出界面时保持后台服务运行
              </div>
              <p className="mt-0.5 text-[11px] leading-snug text-[var(--kb-label-2)]">
                默认关闭。关闭状态下点击「退出 Kitbar」会彻底停止所有托管服务，防止端口与文件占用。
              </p>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={keepDaemon}
              aria-label="退出界面时保持后台服务运行"
              onClick={() => setKeepDaemon((v) => !v)}
              className={`kb-focus relative mt-0.5 inline-flex h-[22px] w-[38px] shrink-0 cursor-pointer items-center rounded-full p-0.5 transition-colors ${
                keepDaemon ? "bg-[#28CD41]" : "bg-black/[0.18]"
              }`}
            >
              <span
                className={`h-[18px] w-[18px] rounded-full bg-white shadow-sm transition-transform ${
                  keepDaemon ? "translate-x-4" : "translate-x-0"
                }`}
              />
            </button>
          </div>
        </div>

        <div className="kb-card p-3">
          <div className="flex items-center justify-between gap-2">
            <div className="min-w-0">
              <div className="text-[11.5px] font-semibold text-[#1D1D1F]">本地隔离目录</div>
              <div className="mt-0.5 truncate font-mono text-[11px] text-[var(--kb-label-2)]">
                {snapshot.kitbarHome}
              </div>
            </div>
            <button
              type="button"
              onClick={() => kitbarApi.openHomeDir()}
              className="kb-focus inline-flex h-7 shrink-0 items-center gap-1 rounded-lg border border-black/[0.09] bg-black/[0.03] px-2.5 text-[11px] font-medium text-[#1D1D1F] hover:bg-black/[0.06] active:scale-95"
            >
              <FolderOpen className="h-3.5 w-3.5" />
              打开
            </button>
          </div>
          <div className="tabular-nums mt-2.5 border-t border-black/[0.06] pt-2 text-[11px] text-[var(--kb-label-2)]">
            守护进程 kitbard v{snapshot.daemonVersion} · 协议 v{snapshot.protocolVersion}
          </div>
        </div>
      </div>
    </div>
  );
}
