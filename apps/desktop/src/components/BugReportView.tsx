import {
  ArrowLeft,
  Bug,
  Check,
  ChevronDown,
  ChevronUp,
  ClipboardCopy,
  ExternalLink,
  Loader2,
  ShieldCheck,
} from "lucide-react";
import { useEffect, useState } from "react";
import {
  isTauriRuntime,
  kitbarApi,
  type BugReportBundle,
  type BugReportContext,
  type SystemStatusView,
} from "../lib/api";

interface BugReportViewProps {
  systems: SystemStatusView[];
  initialSystemId?: string | null;
  initialErrorHint?: string | null;
  onBack: () => void;
}

export function BugReportView({
  systems,
  initialSystemId = null,
  initialErrorHint = null,
  onBack,
}: BugReportViewProps) {
  const [context, setContext] = useState<BugReportContext | null>(null);
  const [title, setTitle] = useState(() => {
    const clean = initialErrorHint?.split("\n")[0]?.trim() ?? "";
    return clean ? clean.slice(0, 60) : "";
  });
  const [steps, setSteps] = useState("");
  const [expectedActual, setExpectedActual] = useState(() =>
    initialErrorHint?.trim() ? `实际报错：${initialErrorHint.trim()}` : "",
  );
  const [includeDiagnostics, setIncludeDiagnostics] = useState(true);
  const [includeDaemonLogs, setIncludeDaemonLogs] = useState(true);
  const [systemId, setSystemId] = useState<string>(initialSystemId ?? "");
  const [previewOpen, setPreviewOpen] = useState(false);
  const [previewBundle, setPreviewBundle] = useState<BugReportBundle | null>(null);
  const [previewDirty, setPreviewDirty] = useState(false);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [copying, setCopying] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [copied, setCopied] = useState(false);
  const [feedback, setFeedback] = useState<{
    kind: "ok" | "error";
    text: string;
  } | null>(null);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    kitbarApi
      .getBugReportContext()
      .then((ctx) => {
        if (active) setContext(ctx);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  const buildRequest = () => ({
    title: title.trim(),
    steps: steps.trim(),
    expectedActual: expectedActual.trim(),
    includeDiagnostics,
    includeDaemonLogs,
    systemId: systemId || null,
    errorHint: initialErrorHint?.trim() ? initialErrorHint.trim() : null,
  });

  const refreshPreview = async () => {
    setPreviewLoading(true);
    setFeedback(null);
    try {
      const bundle = await kitbarApi.prepareBugReport(buildRequest());
      setPreviewBundle(bundle);
      setPreviewDirty(false);
    } catch (err) {
      setFeedback({ kind: "error", text: `生成预览失败：${String(err)}` });
    } finally {
      setPreviewLoading(false);
    }
  };

  const handleTogglePreview = async () => {
    if (previewOpen) {
      setPreviewOpen(false);
      return;
    }
    setPreviewOpen(true);
    await refreshPreview();
  };

  const handleCopyReport = async () => {
    setCopying(true);
    setFeedback(null);
    try {
      const bundle = await kitbarApi.prepareBugReport(buildRequest());
      setPreviewBundle(bundle);
      await navigator.clipboard.writeText(bundle.fullMarkdown);
      setCopied(true);
      setFeedback({
        kind: "ok",
        text:
          bundle.redactedCount > 0
            ? `已复制完整报告（已自动脱敏 ${bundle.redactedCount} 处敏感信息）`
            : "已复制完整报告，可粘贴至 GitHub Issue",
      });
      setTimeout(() => setCopied(false), 1800);
    } catch (err) {
      setFeedback({ kind: "error", text: `复制失败：${String(err)}` });
    } finally {
      setCopying(false);
    }
  };

  const handleSubmit = async () => {
    setSubmitting(true);
    setFeedback(null);
    try {
      const bundle = await kitbarApi.openBugReport(buildRequest());
      setPreviewBundle(bundle);
      if (bundle.truncatedForUrl) {
        try {
          await navigator.clipboard.writeText(bundle.fullMarkdown);
          setFeedback({
            kind: "ok",
            text: "已打开 GitHub 提交页；日志较长，完整脱敏报告已复制到剪贴板，可直接粘贴补充。",
          });
        } catch {
          setFeedback({
            kind: "ok",
            text: "已打开 GitHub 提交页；日志已截断，可点击左下角「复制报告」手动补充。",
          });
        }
      } else {
        setFeedback({
          kind: "ok",
          text:
            bundle.redactedCount > 0
              ? `已打开 GitHub 提交页（已自动脱敏 ${bundle.redactedCount} 处敏感信息）`
              : "已打开 GitHub 提交页，请确认内容后点击提交。",
        });
      }
    } catch (err) {
      setFeedback({ kind: "error", text: `打开 GitHub 提交页失败：${String(err)}` });
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="flex h-full flex-col">
      <div className="kb-bar flex items-center justify-between border-b border-black/[0.08] px-3 py-2.5">
        <button
          type="button"
          onClick={onBack}
          aria-label="返回上一页"
          className="kb-focus inline-flex h-7 items-center gap-1 rounded-lg pr-2 text-[13px] font-semibold text-[#1D1D1F] transition-colors hover:bg-black/[0.05] active:scale-95"
        >
          <ArrowLeft className="h-4 w-4 text-[var(--kb-label-2)]" />
          反馈 Bug
        </button>

        <span className="inline-flex items-center gap-1 rounded-md bg-emerald-500/10 px-1.5 py-0.5 text-[10.5px] font-medium text-[#157828]">
          <ShieldCheck className="h-3 w-3" />
          自动脱敏
        </span>
      </div>

      <div className="flex-1 space-y-2.5 overflow-y-auto p-3">
        <div className="kb-card px-3 py-2">
          <div className="flex items-center gap-1.5 text-[11px] font-medium text-[#1D1D1F]">
            <Bug className="h-3.5 w-3.5 shrink-0 text-[#0071EC]" />
            <span className="truncate">
              {context
                ? `${context.platform} · ${context.appVersion}${context.daemonVersion ? ` (kitbard ${context.daemonVersion})` : ""}`
                : "正在读取运行环境信息..."}
            </span>
          </div>
          <p className="mt-1 text-[10.5px] leading-snug text-[var(--kb-label-2)]">
            免 Git 登录配置，将自动打开预填好的 GitHub Issue 表单；提交前请展开预览并核对个人描述中无敏感信息。
          </p>
          {context && !context.platformMatchesTemplate ? (
            <p className="mt-1 text-[10.5px] leading-snug text-[#9A5600]">
              当前平台（{context.platform}）不在默认下拉选项内，跳转后请在 GitHub 表单中手动选择系统类型。
            </p>
          ) : null}
        </div>

        <div className="kb-card space-y-2.5 p-3">
          <div>
            <label
              htmlFor="kb-bug-title"
              className="block text-[11.5px] font-semibold text-[#1D1D1F]"
            >
              问题标题
            </label>
            <input
              id="kb-bug-title"
              type="text"
              value={title}
              onChange={(e) => {
                setTitle(e.target.value);
                setPreviewDirty(true);
              }}
              placeholder="例如：同步团队清单超时 / 服务无法启动"
              className="kb-focus mt-1 w-full rounded-lg border border-black/[0.1] bg-black/[0.03] px-2.5 py-1.5 text-[11.5px] text-[#1D1D1F] placeholder:text-black/35 focus:border-[#007AFF] focus:bg-white focus:outline-none"
            />
          </div>

          <div>
            <label
              htmlFor="kb-bug-steps"
              className="block text-[11.5px] font-semibold text-[#1D1D1F]"
            >
              复现步骤（可选）
            </label>
            <textarea
              id="kb-bug-steps"
              rows={2}
              value={steps}
              onChange={(e) => {
                setSteps(e.target.value);
                setPreviewDirty(true);
              }}
              placeholder={"1. 打开 Kitbar\n2. 点击……"}
              className="kb-focus mt-1 w-full resize-none rounded-lg border border-black/[0.1] bg-black/[0.03] px-2.5 py-1.5 text-[11.5px] leading-snug text-[#1D1D1F] placeholder:text-black/35 focus:border-[#007AFF] focus:bg-white focus:outline-none"
            />
          </div>

          <div>
            <label
              htmlFor="kb-bug-expected"
              className="block text-[11.5px] font-semibold text-[#1D1D1F]"
            >
              期望行为与实际结果（可选）
            </label>
            <textarea
              id="kb-bug-expected"
              rows={2}
              value={expectedActual}
              onChange={(e) => {
                setExpectedActual(e.target.value);
                setPreviewDirty(true);
              }}
              placeholder="简述期望看到的结果与实际异常"
              className="kb-focus mt-1 w-full resize-none rounded-lg border border-black/[0.1] bg-black/[0.03] px-2.5 py-1.5 text-[11.5px] leading-snug text-[#1D1D1F] placeholder:text-black/35 focus:border-[#007AFF] focus:bg-white focus:outline-none"
            />
          </div>
        </div>

        <div className="kb-card space-y-2 p-3">
          <div className="text-[11.5px] font-semibold text-[#1D1D1F]">附带诊断信息</div>

          <label className="flex cursor-pointer items-center gap-2 text-[11.5px] text-[#1D1D1F]">
            <input
              type="checkbox"
              checked={includeDiagnostics}
              onChange={(e) => {
                setIncludeDiagnostics(e.target.checked);
                setPreviewDirty(true);
              }}
              className="h-3.5 w-3.5 rounded accent-[#0071EC]"
            />
            环境体检与系统状态摘要
          </label>

          <label className="flex cursor-pointer items-center gap-2 text-[11.5px] text-[#1D1D1F]">
            <input
              type="checkbox"
              checked={includeDaemonLogs}
              onChange={(e) => {
                setIncludeDaemonLogs(e.target.checked);
                setPreviewDirty(true);
              }}
              className="h-3.5 w-3.5 rounded accent-[#0071EC]"
            />
            kitbard 守护进程最近日志
          </label>

          {systems.length > 0 ? (
            <div className="pt-0.5">
              <label
                htmlFor="kb-bug-system-log"
                className="block text-[11px] text-[var(--kb-label-2)]"
              >
                指定系统日志（可选）
              </label>
              <select
                id="kb-bug-system-log"
                value={systemId}
                onChange={(e) => {
                  setSystemId(e.target.value);
                  setPreviewDirty(true);
                }}
                className="kb-focus mt-1 w-full rounded-lg border border-black/[0.1] bg-black/[0.03] px-2 py-1 text-[11.5px] text-[#1D1D1F] focus:border-[#007AFF] focus:bg-white focus:outline-none"
              >
                <option value="">不附带系统日志</option>
                {systems.map((sys) => (
                  <option key={sys.id} value={sys.id}>
                    {sys.name} ({sys.id})
                  </option>
                ))}
              </select>
            </div>
          ) : null}

          <button
            type="button"
            onClick={handleTogglePreview}
            className="kb-focus flex w-full items-center justify-between rounded-lg border border-black/[0.08] bg-black/[0.025] px-2.5 py-1.5 text-[11px] font-medium text-[#1D1D1F] hover:bg-black/[0.05]"
          >
            <span>
              预览脱敏报告内容
              {previewBundle && previewBundle.redactedCount > 0
                ? `（已脱敏 ${previewBundle.redactedCount} 处）`
                : ""}
            </span>
            {previewOpen ? (
              <ChevronUp className="h-3.5 w-3.5 text-[var(--kb-label-2)]" />
            ) : (
              <ChevronDown className="h-3.5 w-3.5 text-[var(--kb-label-2)]" />
            )}
          </button>

          {previewOpen ? (
            <div className="space-y-1.5">
              {previewDirty && !previewLoading ? (
                <div className="flex items-center justify-between rounded-lg border border-amber-500/25 bg-amber-50 px-2.5 py-1 text-[10.5px] text-[#9A5600]">
                  <span>内容已修改，当前预览可能已过期</span>
                  <button
                    type="button"
                    onClick={refreshPreview}
                    className="kb-focus shrink-0 font-semibold text-[#0062CE] hover:underline"
                  >
                    刷新预览
                  </button>
                </div>
              ) : null}
              <div className="max-h-36 overflow-y-auto rounded-lg bg-[#1C1C1E] px-2.5 py-2 font-mono text-[10px] leading-relaxed text-[#E5E5EA] select-text">
                {previewLoading ? (
                  <div className="flex items-center gap-1.5 text-[#AEAEB2]">
                    <Loader2 className="h-3 w-3 animate-spin" />
                    正在收集并脱敏...
                  </div>
                ) : previewBundle?.fullMarkdown ? (
                  <pre className="whitespace-pre-wrap break-all">
                    {previewBundle.fullMarkdown}
                  </pre>
                ) : (
                  <div className="text-[#8E8E93]">暂无可预览内容。</div>
                )}
              </div>
            </div>
          ) : null}
        </div>

        {feedback ? (
          <div
            className={`rounded-[10px] border px-2.5 py-2 text-[11px] leading-snug ${
              feedback.kind === "ok"
                ? "border-emerald-500/25 bg-emerald-50 text-[#157828]"
                : "border-red-200 bg-red-50 text-red-700"
            }`}
          >
            {feedback.text}
          </div>
        ) : null}
      </div>

      <div className="kb-bar flex items-center gap-2 border-t border-black/[0.08] px-3 py-2.5">
        <button
          type="button"
          disabled={copying || submitting}
          onClick={handleCopyReport}
          className="kb-focus inline-flex h-8 items-center justify-center gap-1.5 rounded-[10px] border border-black/[0.1] bg-white px-3 text-[11.5px] font-medium text-[#1D1D1F] shadow-sm hover:bg-black/[0.03] active:scale-[0.98] disabled:opacity-50"
        >
          {copying ? (
            <>
              <Loader2 className="h-3.5 w-3.5 animate-spin text-[var(--kb-label-2)]" />
              准备中
            </>
          ) : copied ? (
            <>
              <Check className="h-3.5 w-3.5 text-[#1E8E3E]" />
              已复制
            </>
          ) : (
            <>
              <ClipboardCopy className="h-3.5 w-3.5 text-[var(--kb-label-2)]" />
              复制报告
            </>
          )}
        </button>

        <button
          type="button"
          disabled={submitting}
          onClick={handleSubmit}
          className="kb-focus inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-[10px] bg-[#0071EC] px-3 text-[12px] font-medium text-white shadow-sm hover:bg-[#0062CC] active:scale-[0.98] disabled:opacity-50"
        >
          {submitting ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <ExternalLink className="h-3.5 w-3.5" />
          )}
          前往 GitHub 提交
        </button>
      </div>
    </div>
  );
}
