import {
  AlertTriangle,
  ArrowLeft,
  Bug,
  Check,
  CheckCircle2,
  ClipboardCopy,
  RefreshCw,
  Wrench,
  XCircle,
} from "lucide-react";
import { useEffect, useState } from "react";
import { kitbarApi, type DoctorReport, type DoctorStatus } from "../lib/api";

interface DoctorViewProps {
  onBack: () => void;
  onReportBug?: () => void;
}

function StatusIcon({ status }: { status: DoctorStatus }) {
  if (status === "ok") {
    return <CheckCircle2 className="h-4 w-4 shrink-0 text-[#1E8E3E]" />;
  }
  if (status === "warning") {
    return <AlertTriangle className="h-4 w-4 shrink-0 text-[#D97706]" />;
  }
  return <XCircle className="h-4 w-4 shrink-0 text-[#C5221F]" />;
}

export function DoctorView({ onBack, onReportBug }: DoctorViewProps) {
  const [report, setReport] = useState<DoctorReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [fixingId, setFixingId] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [feedbackMsg, setFeedbackMsg] = useState<string | null>(null);
  const [copiedDiag, setCopiedDiag] = useState(false);

  const loadDoctor = async () => {
    setBusy(true);
    setErrorMsg(null);
    setFeedbackMsg(null);
    try {
      const res = await kitbarApi.runDoctor();
      setReport(res);
    } catch (err) {
      setErrorMsg(String(err));
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    void loadDoctor();
  }, []);

  const handleFix = async (checkId: string | null) => {
    setBusy(true);
    setFixingId(checkId ?? "__all__");
    setErrorMsg(null);
    setFeedbackMsg(null);
    try {
      const next = await kitbarApi.fixDoctor(checkId);
      setReport(next);
      if (checkId) {
        const item = next.checks.find((c) => c.id === checkId);
        if (item?.status === "ok") {
          setFeedbackMsg(`「${item.title}」已修复`);
        } else if (item) {
          setFeedbackMsg(`「${item.title}」仍需处理：${item.detail}`);
        }
      } else {
        const remaining = next.checks.filter((c) => c.status !== "ok");
        if (remaining.length === 0) {
          setFeedbackMsg("全部检查项已恢复正常");
        } else {
          setFeedbackMsg(
            `已尝试修复，仍有 ${remaining.length} 项待处理（${remaining.map((c) => c.title).join("、")}）`,
          );
        }
      }
    } catch (err) {
      setErrorMsg(`修复失败: ${String(err)}`);
    } finally {
      setBusy(false);
      setFixingId(null);
    }
  };

  const handleCopyDiag = async () => {
    setErrorMsg(null);
    try {
      const text = await kitbarApi.getDiagnostics();
      await navigator.clipboard.writeText(text);
      setCopiedDiag(true);
      setTimeout(() => setCopiedDiag(false), 1600);
    } catch (err) {
      setErrorMsg(`复制诊断摘要失败: ${String(err)}`);
    }
  };

  const hasFixable = report?.checks.some((c) => c.fixable && c.status !== "ok") ?? false;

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
          环境体检
        </button>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            disabled={busy}
            onClick={loadDoctor}
            aria-label="重新检查"
            title="重新检查"
            className="kb-focus inline-flex h-7 w-7 items-center justify-center rounded-lg text-[var(--kb-label-2)] hover:bg-black/[0.06] hover:text-[#1D1D1F] active:scale-95"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${busy && !fixingId ? "animate-spin text-[#0071EC]" : ""}`} />
          </button>
          {hasFixable ? (
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleFix(null)}
              className="kb-focus inline-flex h-7 items-center gap-1 rounded-lg bg-[#0071EC] px-2.5 text-[11.5px] font-medium text-white shadow-sm hover:bg-[#0062CC] active:scale-95 disabled:opacity-50"
            >
              <Wrench className="h-3.5 w-3.5" />
              {fixingId === "__all__" ? "修复中..." : "一键修复"}
            </button>
          ) : null}
        </div>
      </div>

      <div className="flex-1 space-y-2.5 overflow-y-auto p-3">
        {errorMsg ? (
          <div className="flex items-start justify-between gap-2 rounded-[10px] border border-red-200 bg-red-50/90 px-3 py-2 text-[11.5px] text-red-700">
            <span className="break-all">{errorMsg}</span>
            <button
              type="button"
              onClick={() => setErrorMsg(null)}
              className="kb-focus shrink-0 rounded px-1.5 py-0.5 font-semibold text-red-700 hover:bg-red-100"
            >
              关闭
            </button>
          </div>
        ) : null}

        {feedbackMsg ? (
          <div className="flex items-start justify-between gap-2 rounded-[10px] border border-[#007AFF]/20 bg-[#007AFF]/[0.06] px-3 py-2 text-[11.5px] leading-snug text-[#1D1D1F]">
            <span className="break-all">{feedbackMsg}</span>
            <button
              type="button"
              onClick={() => setFeedbackMsg(null)}
              className="kb-focus shrink-0 rounded px-1.5 py-0.5 font-semibold text-[#0062CE] hover:bg-[#007AFF]/10"
            >
              关闭
            </button>
          </div>
        ) : null}

        <div className="kb-card divide-y divide-black/[0.06]">
          {report?.checks.map((item) => (
            <div key={item.id} className="px-3 py-2.5">
              <div className="flex items-start justify-between gap-2">
                <div className="flex min-w-0 items-start gap-2">
                  <StatusIcon status={item.status} />
                  <div className="min-w-0">
                    <div className="text-[12px] font-semibold text-[#1D1D1F]">
                      {item.title}
                    </div>
                    <div className="mt-0.5 break-all text-[11px] leading-snug text-[var(--kb-label-2)]">
                      {item.detail}
                    </div>
                  </div>
                </div>
                {item.fixable && item.status !== "ok" ? (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleFix(item.id)}
                    className="kb-focus inline-flex h-[26px] shrink-0 items-center rounded-lg border border-[#007AFF]/25 bg-[#007AFF]/[0.08] px-2.5 text-[11px] font-medium text-[#0062CE] hover:bg-[#007AFF]/[0.15] active:scale-95 disabled:opacity-50"
                  >
                    {fixingId === item.id ? "修复中..." : "修复"}
                  </button>
                ) : null}
              </div>
            </div>
          ))}
        </div>
      </div>

      <div className="kb-bar flex items-center gap-2 border-t border-black/[0.08] px-3 py-2.5">
        <button
          type="button"
          onClick={handleCopyDiag}
          className="kb-focus inline-flex h-8 flex-1 items-center justify-center gap-1.5 rounded-[10px] border border-black/[0.1] bg-white px-3 text-[12px] font-medium text-[#1D1D1F] shadow-sm hover:bg-black/[0.03] active:scale-[0.98]"
        >
          {copiedDiag ? (
            <>
              <Check className="h-3.5 w-3.5 text-[#1E8E3E]" />
              已复制摘要
            </>
          ) : (
            <>
              <ClipboardCopy className="h-3.5 w-3.5 text-[var(--kb-label-2)]" />
              复制诊断摘要
            </>
          )}
        </button>
        {onReportBug ? (
          <button
            type="button"
            onClick={onReportBug}
            className="kb-focus inline-flex h-8 shrink-0 items-center justify-center gap-1.5 rounded-[10px] bg-[#0071EC] px-3 text-[12px] font-medium text-white shadow-sm hover:bg-[#0062CC] active:scale-[0.98]"
          >
            <Bug className="h-3.5 w-3.5" />
            反馈 Bug
          </button>
        ) : null}
      </div>
    </div>
  );
}
