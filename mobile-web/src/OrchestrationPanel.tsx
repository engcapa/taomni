import { useCallback, useEffect, useState } from "react";
import { errorText, request, type Instance } from "./api";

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
    runs: { id: string; projectId: string; objective: string; state: string }[];
    tasks: { id: string; runId: string; title: string; state: string; branch: string }[];
    approvals: {
      id: string;
      taskId: string;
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
}

export function OrchestrationPanel({ instance, online }: { instance: Instance; online: boolean }) {
  const [data, setData] = useState<MobileOrchSnapshot | null>(null);
  const [error, setError] = useState("");
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [statusMsg, setStatusMsg] = useState("");

  const load = useCallback(() => {
    void request<MobileOrchSnapshot>(instance, "/orchestration/snapshot")
      .then((res) => {
        setData(res);
        setError("");
      })
      .catch((err) => setError(errorText(err)));
  }, [instance]);

  useEffect(() => {
    load();
  }, [load]);

  const caps = data?.deviceCapabilities ?? { observe: true, reply: false, approve: false, operate: false };
  const openQuestions = (data?.snapshot.questions ?? []).filter((q) => q.status === "open");
  const openApprovals = (data?.snapshot.approvals ?? []).filter((a) => a.state === "open");

  const submitAnswer = async (q: MobileOrchSnapshot["snapshot"]["questions"][number]) => {
    const body = (drafts[q.id] ?? "").trim();
    if (!body || !online || !caps.reply) return;
    try {
      await request(instance, "/orchestration/answer", {
        questionId: q.id,
        dispatchId: q.dispatchId,
        revision: q.revision,
        body,
      });
      setDrafts((prev) => ({ ...prev, [q.id]: "" }));
      setStatusMsg("答复已提交");
      load();
    } catch (err) {
      setError(errorText(err));
    }
  };

  const decideApproval = async (
    a: MobileOrchSnapshot["snapshot"]["approvals"][number],
    decision: "allow" | "deny",
  ) => {
    // Strictly never queue or replay approvals while offline!
    if (!online || !caps.approve) return;
    try {
      await request(instance, "/orchestration/approve", {
        approvalId: a.id,
        expectedRevision: Number(a.revision),
        expectedOwnerLabel: a.ownerLabel,
        previewHash: a.previewHash,
        decision,
        cachedOffline: false,
      });
      setStatusMsg(decision === "allow" ? "已批准" : "已拒绝");
      load();
    } catch (err) {
      setError(errorText(err));
    }
  };

  const handoverToDesktop = async (runId: string) => {
    if (!online || !caps.operate) return;
    try {
      await request(instance, "/orchestration/workspace", {
        action: "handover",
        targetDir: "/workspace",
        runId,
      });
      setStatusMsg("已请求接续至桌面端");
    } catch (err) {
      setError(errorText(err));
    }
  };

  return (
    <section className="card" data-testid="mobile-orchestration-panel">
      <div className="section-heading">
        <h2>编排监督 · Runs ({data?.snapshot.runs.length ?? 0})</h2>
        <button type="button" data-testid="mobile-orch-refresh" onClick={load}>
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
      {!online && (
        <p className="security-note" data-testid="mobile-orch-offline-guard">
          离线模式：答复草稿已保留在本地；批准操作不可离线提交或重连自动补发。
        </p>
      )}

      {openApprovals.map((a) => (
        <article key={a.id} className="card" data-testid={`mobile-orch-approval-${a.id}`}>
          <strong>待审批：{a.preview?.target ?? a.taskId}</strong>
          <p className="muted">{a.preview?.summary ?? ""}</p>
          <div className="heading-actions">
            <button
              type="button"
              data-testid={`mobile-orch-deny-${a.id}`}
              disabled={!online || !caps.approve}
              onClick={() => void decideApproval(a, "deny")}
            >
              拒绝
            </button>
            <button
              type="button"
              className="primary"
              data-testid={`mobile-orch-allow-${a.id}`}
              disabled={!online || !caps.approve}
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
          <textarea
            rows={2}
            data-testid={`mobile-orch-draft-${q.id}`}
            value={drafts[q.id] ?? ""}
            onChange={(e) => setDrafts((prev) => ({ ...prev, [q.id]: e.target.value }))}
            placeholder="输入答复草稿…"
          />
          <button
            type="button"
            className="primary"
            data-testid={`mobile-orch-answer-${q.id}`}
            disabled={!online || !caps.reply || !(drafts[q.id] ?? "").trim()}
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
          {caps.operate && (
            <button
              type="button"
              data-testid={`mobile-orch-handover-${run.id}`}
              disabled={!online}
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
