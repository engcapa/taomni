import { WorkspaceActions } from "./WorkspaceActions";
import { hasUnboundLegacyDrafts, loadDrafts, saveDrafts, type ReplyDraft } from "./orchDrafts";
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, errorText, request, type Instance } from "./api";

export interface MobileOrchCapabilities {
  observe: boolean;
  reply: boolean;
  approve: boolean;
  operate: boolean;
}

export interface MobileOrchSnapshot {
  snapshot: {
    generation: string;
    watermarkSeq: string;
    runs: { mobileHandover?: { id?: string; state: string; targetDir: string; direction?: "desktop" | "mobile" } | null; id: string; projectId: string; objective: string; state: string }[];
    tasks: { id: string; runId: string; title: string; state: string; branch: string }[];
    approvals: {
      id: string;
      taskId: string;
      targetId?: string;
      revision: string;
      ownerLabel: string;
      previewHash: string;
      state: string;
      personOnly: boolean;
      preview: { summary?: string; target?: string };
    }[];
    questions: { id: string; dispatchId: string; revision: string; body: string; status: string }[];
  };
  deviceCapabilities?: MobileOrchCapabilities;
  authorizedWorkspaceRoots?: string[];
  allowedCloneOrigins?: string[];
}

type Props = { instance: Instance; online: boolean };
type Question = MobileOrchSnapshot["snapshot"]["questions"][number];

export function OrchestrationPanel(props: Props) {
  return <DevicePanel key={JSON.stringify([props.instance.id, props.instance.deviceId, props.instance.endpoint])} {...props} />;
}

function DevicePanel({ instance, online }: Props) {
  const [data, setData] = useState<MobileOrchSnapshot | null>(null);
  const [error, setError] = useState("");
  const [drafts, setDrafts] = useState<Record<string, ReplyDraft>>({});
  const [memoryOnly, setMemoryOnly] = useState(false);
  const [legacyDrafts] = useState(() => hasUnboundLegacyDrafts(instance));
  const [synced, setSynced] = useState(false);
  const [sending, setSending] = useState(false);
  const seq = useRef(0);
  const latestSnapshot = useRef(false);
  const latest = useRef(drafts);
  const [selectedRoot, setSelectedRoot] = useState("");
  const [statusMsg, setStatusMsg] = useState("");

  const updateDraft = (q: Question, text: string) => {
    if (!data) return;
    const next = { ...latest.current };
    if (text) {
      next[q.id] = { text, dispatchId: q.dispatchId, revision: q.revision, generation: data.snapshot.generation };
    } else delete next[q.id];
    latest.current = next;
    setDrafts(next);
    void saveDrafts(instance, next).then((saved) => setMemoryOnly(!saved));
  };
  const conflict = (q: Question) => {
    const draft = drafts[q.id];
    return draft && (draft.generation !== data?.snapshot.generation ||
      draft.dispatchId !== q.dispatchId || draft.revision !== q.revision);
  };

  const handleError = useCallback((err: unknown) => {
    if (err instanceof ApiError && ["unauthorized", "capability_denied"].includes(err.code)) {
      latestSnapshot.current = false;
      latest.current = {};
      setData(null);
      setDrafts({});
      setSelectedRoot("");
      setSynced(false);
    }
    setError(errorText(err));
  }, []);

  const load = useCallback(() => {
    if (!online && latestSnapshot.current) {
      setSynced(false);
      return;
    }
    const ticket = ++seq.current;
    setSynced(false);
    void Promise.all([
      request<MobileOrchSnapshot>(instance, "/orchestration/snapshot"),
      loadDrafts(instance).catch(() => { setMemoryOnly(true); return {}; }),
    ]).then(([res, saved]) => {
      if (ticket !== seq.current) return;
      latest.current = saved;
      setDrafts(saved);
      latestSnapshot.current = true;
      setData(res);
      setSynced(online);
      setError("");
      const roots = res.authorizedWorkspaceRoots ?? [];
      setSelectedRoot((cur) => roots.includes(cur) ? cur : roots[0] ?? "");
    }).catch((err) => { if (ticket === seq.current) handleError(err); });
  }, [instance, online, handleError]);

  useEffect(() => {
    load();
    return () => { ++seq.current; };
  }, [load]);

  const caps = data?.deviceCapabilities ?? { observe: true, reply: false, approve: false, operate: false };
  const roots = data?.authorizedWorkspaceRoots ?? [];
  const [folder, setFolder] = useState("");
  const root = selectedRoot || roots[0] || "";
  const effectiveTargetDir = root && /^[\p{L}\p{N}_-][\p{L}\p{N}_.-]{0,99}$/u.test(folder) && !folder.endsWith(".")
    ? root.replace(/[\\/]+$/, "") + (root.includes("\\") ? "\\" : "/") + folder : "";
  const openQuestions = (data?.snapshot.questions ?? []).filter((q) => q.status === "open");
  const openApprovals = (data?.snapshot.approvals ?? []).filter((a) => a.state === "open");

  const submitAnswer = async (q: MobileOrchSnapshot["snapshot"]["questions"][number]) => {
    const body = (drafts[q.id]?.text ?? "").trim();
    if (!body || !online || !synced || sending || conflict(q) || !caps.reply || !data) return;
    setSending(true);
    try {
      await request(instance, "/orchestration/answer", {
        questionId: q.id,
        dispatchId: q.dispatchId,
        revision: q.revision,
        expectedGeneration: data.snapshot.generation,
        body,
      });
      updateDraft(q, "");
      setStatusMsg("答复已提交");
      load();
    } catch (err) {
      handleError(err);
    } finally {
      setSending(false);
    }
  };

  const decideApproval = async (
    a: MobileOrchSnapshot["snapshot"]["approvals"][number],
    decision: "allow" | "deny",
  ) => {
    // Strictly never queue or replay approvals while offline!
    if (!online || !synced || sending || !caps.approve || !data || !a.targetId) return;
    setSending(true);
    try {
      await request(instance, "/orchestration/approve", {
        approvalId: a.id,
        expectedRevision: Number(a.revision),
        expectedOwnerLabel: a.ownerLabel,
        expectedGeneration: data.snapshot.generation,
        expectedTargetId: a.targetId,
        previewHash: a.previewHash,
        decision,
        cachedOffline: false,
      });
      setStatusMsg(decision === "allow" ? "已批准" : "已拒绝");
      load();
    } catch (err) {
      handleError(err);
    } finally {
      setSending(false);
    }
  };

  const handoverToDesktop = async (runId: string) => {
    if (!online || !synced || sending || !caps.operate || !effectiveTargetDir) return;
    setSending(true);
    try {
      const res = await request<{ handover?: boolean; targetDir?: string }>(
        instance,
        "/orchestration/workspace",
        {
          action: "handover",
          expectedGeneration: data?.snapshot.generation,
          targetDir: effectiveTargetDir,
          runId,
        },
      );
      load();
      setStatusMsg(`已请求接续至桌面端（${res.targetDir ?? effectiveTargetDir}）`);
    } catch (err) {
      handleError(err);
    } finally {
      setSending(false);
    }
  };

  const decideHandover = async (run: MobileOrchSnapshot["snapshot"]["runs"][number], accepted: boolean) => {
    const offer = run.mobileHandover;
    if (!online || !synced || sending || !caps.operate || !data || !offer?.id || offer.direction !== "mobile" || offer.state !== "pending") return;
    setSending(true);
    setError("");
    try {
      const receipt = await request<{ id: string; runId: string; state: string; direction: string }>(
        instance, "/orchestration/workspace", {
          action: accepted ? "handover_accept" : "handover_reject", handoverId: offer.id,
          runId: run.id, targetDir: offer.targetDir, expectedGeneration: data.snapshot.generation,
        },
      );
      if (receipt.id !== offer.id || receipt.runId !== run.id || receipt.direction !== "mobile"
        || receipt.state !== (accepted ? "accepted" : "rejected")) throw new Error("交接回执与原请求不符");
      if (accepted) setStatusMsg("已接收手机接续请求，可在此继续监督。");
      else setStatusMsg("已拒绝手机接续请求。");
      load();
    } catch (err) {
      handleError(err);
    } finally {
      setSending(false);
    }
  };

  return (
    <section className="card" data-testid="mobile-orchestration-panel">
      <div className="section-heading">
        <h2>编排监督 · Runs ({data?.snapshot.runs.length ?? 0})</h2>
        <button type="button" data-testid="mobile-orch-refresh" disabled={sending} onClick={load}>
          刷新
        </button>
      </div>
      {error && (
        <p className="error" role="alert" data-testid="mobile-orch-error">
          {error}
        </p>
      )}
      {statusMsg && (
        <p role="status" data-testid="mobile-orch-status">
          {statusMsg}
        </p>
      )}
      {memoryOnly && <p role="alert">设备加密存储不可用，草稿仅在当前页面保留。</p>}
      {legacyDrafts && <p role="alert">旧版草稿未绑定配对设备，已保留原数据但不自动读取，请由原持有人核对处理。</p>}
      {online && !synced && <button type="button" onClick={load}>重新同步</button>}
      {!online && (
        <p className="security-note" data-testid="mobile-orch-offline-guard">
          离线可编辑草稿，重新连接后需核对目标并手动提交。
        </p>
      )}

      {roots.length > 0 && caps.operate && (
        <div className="heading-actions">
          <label htmlFor="mobile-orch-workspace-select">授权工作区根目录</label>
          <select
            id="mobile-orch-workspace-select"
            data-testid="mobile-orch-workspace-select"
            value={root}
            disabled={sending}
            onChange={(e) => { setSelectedRoot(e.target.value); setFolder(""); setStatusMsg(""); }}
          >
            {roots.map((root) => (
              <option key={root} value={root}>
                {root}
              </option>
            ))}
          </select>
          <label>工作区子目录
            <input data-testid="mobile-orch-folder" value={folder} disabled={sending}
              onChange={(event) => { setFolder(event.target.value); setStatusMsg(""); }} />
          </label>
          {folder && !effectiveTargetDir && <p role="alert">请填写单个目录名。</p>}
          {effectiveTargetDir && data && <WorkspaceActions key={JSON.stringify([effectiveTargetDir, data.snapshot.generation])}
            instance={instance} generation={data.snapshot.generation} target={effectiveTargetDir}
            origins={data.allowedCloneOrigins ?? []} disabled={!online || !synced || sending}
            setSending={setSending} />}
        </div>
      )}

      {openApprovals.map((a) => (
        <article key={a.id} className="card" data-testid={`mobile-orch-approval-${a.id}`}>
          <strong>待审批：{a.targetId ?? "目标未确认，请刷新"}</strong>
          <p className="muted">{a.preview?.summary ?? ""}</p>
          <div className="heading-actions">
            <button
              type="button"
              data-testid={`mobile-orch-deny-${a.id}`}
              disabled={!online || !synced || sending || !caps.approve || !a.targetId}
              onClick={() => void decideApproval(a, "deny")}
            >
              拒绝
            </button>
            <button
              type="button"
              className="primary"
              data-testid={`mobile-orch-allow-${a.id}`}
              disabled={!online || !synced || sending || !caps.approve || !a.targetId}
              onClick={() => void decideApproval(a, "allow")}
            >
              批准
            </button>
          </div>
        </article>
      ))}

      {openQuestions.map((q) => (
        <article key={q.id} className="card" data-testid={`mobile-orch-question-${q.id}`}>
          <p>{q.body}</p>
          {conflict(q) && <div role="alert">
            原问题版本或目标已变化，请重新核对草稿。
            <button type="button" disabled={sending || (online && !synced)} onClick={() => updateDraft(q, drafts[q.id].text)}>沿用草稿</button>
            <button type="button" disabled={sending || (online && !synced)} onClick={() => updateDraft(q, "")}>丢弃草稿</button>
          </div>}
          <textarea
            aria-label="答复草稿"
            disabled={Boolean(conflict(q)) || sending || (online && !synced)}
            rows={2}
            data-testid={`mobile-orch-draft-${q.id}`}
            value={drafts[q.id]?.text ?? ""}
            onChange={(e) => updateDraft(q, e.target.value)}
            placeholder="输入答复草稿…"
          />
          <button
            type="button"
            className="primary"
            data-testid={`mobile-orch-answer-${q.id}`}
            disabled={!online || !synced || sending || Boolean(conflict(q)) || !caps.reply || !(drafts[q.id]?.text ?? "").trim()}
            onClick={() => void submitAnswer(q)}
          >
            发送答复
          </button>
        </article>
      ))}

      {(data?.snapshot.runs ?? []).map((run) => (
        <div key={run.id} className="heading-actions" data-testid={`mobile-orch-run-${run.id}`}>
          <span>
            {run.projectId} · {run.objective} ({run.state})
          </span>
          {caps.operate && run.mobileHandover && (
            <span role="status" data-testid="mobile-orch-handover-status">
              {(run.mobileHandover.direction === "mobile"
                ? ({ pending: "桌面请求手机接续", accepted: "手机已接收", rejected: "手机已拒绝", expired: "交接已过期", revoked: "设备授权已撤销" } as Record<string, string>)
                : ({ pending: "等待桌面确认", accepted: "桌面已接收", rejected: "桌面已拒绝", expired: "交接已过期", revoked: "设备授权已撤销" } as Record<string, string>))[run.mobileHandover.state] ?? "未知交接状态"}
              {" · "}{run.mobileHandover.targetDir}
            </span>
          )}
          {caps.operate && run.mobileHandover?.direction === "mobile" && run.mobileHandover.state === "pending" && <>
            <button type="button" className="primary" data-testid="mobile-orch-handover-accept"
              disabled={!online || !synced || sending} onClick={() => void decideHandover(run, true)}>接收手机接续</button>
            <button type="button" data-testid="mobile-orch-handover-reject"
              disabled={!online || !synced || sending} onClick={() => void decideHandover(run, false)}>拒绝手机接续</button>
          </>}
          {caps.operate && (
            <button
              type="button"
              data-testid={`mobile-orch-handover-${run.id}`}
              disabled={!online || !synced || sending || !effectiveTargetDir || run.mobileHandover?.state === "pending"}
              onClick={() => void handoverToDesktop(run.id)}
            >
              交接桌面
            </button>
          )}
        </div>
      ))}
    </section>
  );
}
