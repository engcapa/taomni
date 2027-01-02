import { canWithdraw, handoverLabel, recordReceipt, reviewResult, unconfirmed, type Action, type Review, type Run } from "./orchestrationHandover";
import { WorkspaceActions } from "./WorkspaceActions";
import { currentDraftReplyEpoch, hasUnboundLegacyDrafts, isDraftPairingRevoked, loadDrafts, recordDraftReplyAuthority, revokeDraftPairing, saveDrafts, watchDraftPairingRevoked, type ReplyDraft } from "./orchDrafts";
import { useCallback, useEffect, useId, useRef, useState } from "react";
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
    runs: { mobileHandover?: { id?: string; state: string; targetDir: string; expires?: number; direction?: "desktop" | "mobile" } | null; id: string; projectId: string; objective: string; state: string }[];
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
  deviceAuthorityRevision?: string;
  replyAuthorityEpoch?: string;
  authorizedWorkspaceRoots?: string[];
  allowedCloneOrigins?: string[];
}

type Props = { instance: Instance; online: boolean; authorityChange?: number };
type Question = MobileOrchSnapshot["snapshot"]["questions"][number];

export function OrchestrationPanel(props: Props) {
  return <DevicePanel key={JSON.stringify([props.instance.id, props.instance.deviceId, props.instance.endpoint])} {...props} />;
}

function DevicePanel({ instance, online, authorityChange = 0 }: Props) {
  const [snapshotData, setData] = useState<MobileOrchSnapshot | null>(null);
  const [snapshotAuthority, setSnapshotAuthority] = useState(authorityChange);
  // Render gating is synchronous with the notice; a passive effect cannot
  // leave old approval/reply/operate controls enabled for one extra paint.
  const authorityCurrent = snapshotAuthority === authorityChange;
  const data = authorityCurrent ? snapshotData : null;
  const authorityRef = useRef(authorityChange);
  authorityRef.current = authorityChange;
  const label = useId();
  const withdrawFocus = useRef<{ button: HTMLButtonElement; runId: string } | null>(null);
  const handoverRequest = useRef<AbortController | null>(null);
  const handoverReview = useRef<Review | null>(null);
  const connected = useRef(online);
  connected.current = online;
  const mounted = useRef(true);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; handoverRequest.current?.abort(); }; }, []);
  const [error, setError] = useState("");
  const [draftData, setDrafts] = useState<Record<string, ReplyDraft>>({});
  // Bind UI callbacks to the epoch used to read these drafts, not the epoch
  // a later storage-event/regrant might have committed in another tab.
  const displayedEpoch = useRef<string | null>(null);
  const draftEpoch = displayedEpoch.current;
  const replyEpochCurrent = draftEpoch !== null && currentDraftReplyEpoch(instance) === draftEpoch;
  const drafts = replyEpochCurrent ? draftData : {};
  const [memoryOnly, setMemoryOnly] = useState(false);
  const [legacyDrafts] = useState(() => hasUnboundLegacyDrafts(instance));
  const [synced, setSynced] = useState(false);
  const [localDraftsOnly, setLocalDraftsOnly] = useState(false);
  const [sending, setSending] = useState(false);
  const seq = useRef(0);
  const draftVersion = useRef(0);
  const replyBlocked = useRef(false);
  const latestSnapshot = useRef(false);
  const latestSnapshotAuthority = useRef(authorityChange);
  const latest = useRef(draftData);
  const [selectedRoot, setSelectedRoot] = useState("");
  const [statusMsg, setStatusMsg] = useState("");
  const [handoverMessage, setHandoverMessage] = useState("");

  useEffect(() => {
    if (sending || !synced || !handoverMessage) return;
    const origin = withdrawFocus.current;
    withdrawFocus.current = null;
    if (!origin || !data || !online || handoverMessage === unconfirmed) return;
    if (document.activeElement !== origin.button && document.activeElement !== document.body) return;
    const index = data.snapshot.runs.findIndex(run => run.id === origin.runId);
    document.getElementById(`${label}-result-${index}`)?.focus();
  }, [data, handoverMessage, label, online, sending, synced]);

  const interruptHandover = useCallback(() => {
    if (!handoverRequest.current) return;
    handoverRequest.current.abort();
    handoverRequest.current = null;
    setSending(false);
  }, []);

  const storeDrafts = useCallback((next: Record<string, ReplyDraft>, expectedEpoch = displayedEpoch.current) => {
    if (expectedEpoch === null || currentDraftReplyEpoch(instance) !== expectedEpoch) return;
    const version = ++draftVersion.current;
    latest.current = next;
    setDrafts(next);
    void saveDrafts(instance, next, expectedEpoch).then((saved) => {
      if (draftVersion.current === version && mounted.current && currentDraftReplyEpoch(instance) === expectedEpoch) setMemoryOnly(!saved);
    });
  }, [instance]);
  const updateLocalDraft = (id: string, value: ReplyDraft | null) => {
    if (!authorityCurrent || replyBlocked.current || draftEpoch === null || currentDraftReplyEpoch(instance) !== draftEpoch) return;
    const next = { ...latest.current };
    if (value?.text) next[id] = value;
    else delete next[id];
    storeDrafts(next, draftEpoch);
  };
  const updateDraft = (q: Question, text: string) => {
    if (!data || data.deviceCapabilities?.observe !== true || data.deviceCapabilities?.reply !== true) return;
    updateLocalDraft(q.id, text ? {
      text, dispatchId: q.dispatchId, revision: q.revision, generation: data.snapshot.generation,
    } : null);
  };
  const conflict = (q: Question) => {
    const draft = drafts[q.id];
    return draft && (draft.generation !== data?.snapshot.generation ||
      draft.dispatchId !== q.dispatchId || draft.revision !== q.revision);
  };

  const handleError = useCallback((err: unknown, replyAuthority = false) => {
    if (err instanceof ApiError && ["unauthorized", "origin_denied", "capability_denied", "reply_authority_changed"].includes(err.code)) {
      // A denied snapshot or reply, and any revoked pairing, must not leave
      // drafts available on the next cold offline start. Other capabilities
      // may be independently revoked; hide their stale view until resynced.
      ++seq.current;
      interruptHandover();
      withdrawFocus.current = null;
      handoverReview.current = null;
      setHandoverMessage("");
      replyBlocked.current = true;
      if (err.code !== "capability_denied" && err.code !== "reply_authority_changed") {
        revokeDraftPairing(instance);
        ++draftVersion.current;
        latest.current = {};
        setDrafts({});
      } else if (replyAuthority && err.code !== "reply_authority_changed") storeDrafts({});
      else {
        ++draftVersion.current;
        latest.current = {};
        setDrafts({});
      }
      latestSnapshot.current = false;
      setData(null);
      setSnapshotAuthority(authorityChange);
      setLocalDraftsOnly(false);
      setSelectedRoot("");
      setStatusMsg("");
      setSynced(false);
    }
    setError(errorText(err));
  }, [instance, storeDrafts, authorityChange, interruptHandover]);

  const load = useCallback(() => {
    // A detached request may already have committed. Stop waiting for that
    // response and read the host on reconnect, never retry a mutation here.
    interruptHandover();
    const notice = latestSnapshotAuthority.current !== authorityChange;
    if (!online || notice) withdrawFocus.current = null;
    // A fresh socket hello also advances the notice. A known original
    // revision can still be compared against the authenticated reread.
    if (notice && !handoverReview.current?.authority) handoverReview.current = null;
    setHandoverMessage(handoverReview.current ? unconfirmed : "");
    if (isDraftPairingRevoked(instance)) {
      handleError(new ApiError("unauthorized"));
      return;
    }
    if (!online && latestSnapshot.current && latestSnapshotAuthority.current === authorityChange) {
      setSynced(false);
      return;
    }
    const ticket = ++seq.current;
    const current = () => mounted.current && ticket === seq.current && authorityRef.current === authorityChange;
    if (latestSnapshotAuthority.current !== authorityChange) {
      latestSnapshot.current = false;
      setStatusMsg("");
      setError("");
    }
    const version = draftVersion.current;
    const rejectStaleSnapshot = () => {
      latestSnapshot.current = false;
      handoverReview.current = null;
      setHandoverMessage("");
      replyBlocked.current = true;
      ++draftVersion.current;
      displayedEpoch.current = null;
      latest.current = {};
      setDrafts({});
      setData(null);
      setSnapshotAuthority(authorityChange);
      setLocalDraftsOnly(false);
      setSynced(false);
      setError("设备授权已变化，请重新同步。");
      // A stale snapshot is not evidence that a newer valid draft is revoked.
      // Do not erase the other tab's newly authorized persistent entry.
    };
    setSynced(false);
    const readEpoch = currentDraftReplyEpoch(instance);
    const draftRead = loadDrafts(instance).catch(() => {
      if (current()) setMemoryOnly(true);
      return {};
    });
    const applyDrafts = (saved: Record<string, ReplyDraft>, epoch: string | null) => {
      if (currentDraftReplyEpoch(instance) !== epoch) return false;
      // Keep newer edits only within the same epoch. A different epoch always
      // discards the old in-memory text, including late callbacks.
      if (displayedEpoch.current === epoch && version !== draftVersion.current) return true;
      displayedEpoch.current = epoch;
      latest.current = epoch === null ? {} : saved;
      setDrafts(latest.current);
      return true;
    };
    const showLocalOnly = async () => {
      const saved = await draftRead;
      if (!current() || replyBlocked.current) return;
      if (!applyDrafts(saved, readEpoch)) return;
      setData(null);
      setSnapshotAuthority(authorityChange);
      setLocalDraftsOnly(true);
    };
    if (!online && !navigator.onLine) {
      void showLocalOnly();
      return;
    }
    void Promise.all([request<MobileOrchSnapshot>(instance, "/orchestration/snapshot"), draftRead]).then(async ([res, saved]) => {
      if (!current()) return;
      if (isDraftPairingRevoked(instance)) {
        handleError(new ApiError("unauthorized"));
        return;
      }
      replyBlocked.current = res.deviceCapabilities?.observe !== true || res.deviceCapabilities?.reply !== true;
      // If the HTTP snapshot is newer than the notice, apply its reply epoch
      // first and then reread the local fence instead of showing pre-epoch drafts.
      if (typeof res.replyAuthorityEpoch === "string") {
        if (!recordDraftReplyAuthority(instance, res.replyAuthorityEpoch,
          res.deviceCapabilities?.observe === true && !replyBlocked.current)) { rejectStaleSnapshot(); return; }
        if (replyBlocked.current) {
          ++draftVersion.current;
          displayedEpoch.current = null;
          latest.current = {};
          setDrafts({});
          setMemoryOnly(false);
        }
        else {
          const currentDrafts = await loadDrafts(instance).catch(() => ({}));
          if (!current()) return;
          if (!applyDrafts(currentDrafts, res.replyAuthorityEpoch)) { rejectStaleSnapshot(); return; }
        }
      } else if (replyBlocked.current) {
        // Legacy API has no epoch metadata; clear only the entry actually read.
        storeDrafts({}, readEpoch);
        displayedEpoch.current = null;
      } else if (!applyDrafts(saved, readEpoch)) { rejectStaleSnapshot(); return; }
      latestSnapshot.current = true;
      latestSnapshotAuthority.current = authorityChange;
      setSnapshotAuthority(authorityChange);
      setLocalDraftsOnly(false);
      if (online && handoverReview.current) {
        setHandoverMessage(reviewResult(handoverReview.current, res));
        handoverReview.current = null;
      }
      setData(res);
      setSynced(online);
      setError("");
      const roots = res.authorizedWorkspaceRoots ?? [];
      setSelectedRoot((cur) => roots.includes(cur) ? cur : roots[0] ?? "");
    }).catch((err) => {
      if (!current()) return;
      withdrawFocus.current = null;
      if (latestSnapshotAuthority.current !== authorityChange) {
        handoverReview.current = null;
        setHandoverMessage("");
        setData(null);
        setSnapshotAuthority(authorityChange);
        setLocalDraftsOnly(false);
      }
      handleError(err, true);
      if (!online && err instanceof ApiError && err.code === "connection_failed") void showLocalOnly();
    });
  }, [instance, online, authorityChange, handleError, storeDrafts, interruptHandover]);

  useEffect(() => {
    load();
    return () => { ++seq.current; };
  }, [load]);
  useEffect(() => watchDraftPairingRevoked(instance, () => {
    ++seq.current;
    handleError(new ApiError("unauthorized"));
  }), [instance, handleError]);

  const snapshotCaps = data?.deviceCapabilities ?? { observe: true, reply: false, approve: false, operate: false };
  const caps = { ...snapshotCaps, operate: snapshotCaps.observe === true && snapshotCaps.operate === true, reply: snapshotCaps.observe && snapshotCaps.reply && replyEpochCurrent && data?.replyAuthorityEpoch === draftEpoch };
  const roots = data?.authorizedWorkspaceRoots ?? [];
  const [folder, setFolder] = useState("");
  const root = selectedRoot || roots[0] || "";
  const effectiveTargetDir = root && /^[\p{L}\p{N}_-][\p{L}\p{N}_.-]{0,99}$/u.test(folder) && !folder.endsWith(".")
    ? root.replace(/[\\/]+$/, "") + (root.includes("\\") ? "\\" : "/") + folder : "";
  const openQuestions = (data?.snapshot.questions ?? []).filter((q) => q.status === "open");
  const openApprovals = (data?.snapshot.approvals ?? []).filter((a) => a.state === "open");
  const unmatchedDrafts = (localDraftsOnly && authorityCurrent) || caps.reply
    ? Object.entries(drafts).filter(([id]) => !openQuestions.some((q) => q.id === id))
    : [];

  const actionCurrent = () => mounted.current && authorityRef.current === authorityChange && !isDraftPairingRevoked(instance);
  const submitAnswer = async (q: MobileOrchSnapshot["snapshot"]["questions"][number]) => {
    const body = (drafts[q.id]?.text ?? "").trim();
    if (!body || !online || !synced || sending || conflict(q) || !caps.reply || !data ||
        draftEpoch === null || data.replyAuthorityEpoch !== draftEpoch || currentDraftReplyEpoch(instance) !== draftEpoch) return;
    setSending(true);
    try {
      await request(instance, "/orchestration/answer", {
        questionId: q.id,
        dispatchId: q.dispatchId,
        revision: q.revision,
        expectedGeneration: data.snapshot.generation,
        replyAuthorityEpoch: draftEpoch,
        body,
      });
      if (!actionCurrent() || currentDraftReplyEpoch(instance) !== draftEpoch) return;
      updateDraft(q, "");
      setStatusMsg("答复已提交");
      load();
    } catch (err) {
      if (actionCurrent()) {
        if (err instanceof ApiError && err.code === "reply_authority_changed") {
          recordDraftReplyAuthority(instance, draftEpoch, false);
        }
        handleError(err, true);
      }
    } finally {
      if (mounted.current) setSending(false);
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
      if (!actionCurrent()) return;
      setStatusMsg(decision === "allow" ? "已批准" : "已拒绝");
      load();
    } catch (err) {
      if (actionCurrent()) handleError(err);
    } finally {
      if (mounted.current) setSending(false);
    }
  };

  const handover = async (run: Run, action: Action, button?: HTMLButtonElement) => {
    if (!online || !synced || sending || handoverRequest.current || !caps.operate || !data ||
        !actionCurrent() || !data.snapshot.generation || !run.id) return;
    const offer = run.mobileHandover;
    const create = action === "handover";
    if (create && (!effectiveTargetDir || offer?.state === "pending")) return;
    if (!create && (!offer?.id || !offer.targetDir || offer.state !== "pending" ||
        (action === "handover_withdraw" ? !canWithdraw(offer) : offer.direction !== "mobile"))) return;

    const intent: Review = {
      action, runId: run.id, generation: data.snapshot.generation, authority: data.deviceAuthorityRevision,
      targetDir: create ? effectiveTargetDir : offer!.targetDir,
      id: create ? undefined : offer!.id, expires: create ? undefined : offer!.expires,
    };
    const ticket = seq.current;
    const controller = new AbortController();
    withdrawFocus.current = button && document.activeElement === button ? { button, runId: run.id } : null;
    handoverRequest.current = controller;
    handoverReview.current = intent;
    const current = () => actionCurrent() && connected.current && ticket === seq.current &&
      handoverRequest.current === controller && !controller.signal.aborted;
    setSending(true);
    setError("");
    setStatusMsg("");
    setHandoverMessage(action === "handover_withdraw" ? "正在核对撤回结果…" : "正在核对交接结果…");
    try {
      const receipt = await request<Record<string, unknown>>(instance, "/orchestration/workspace", {
        action, runId: run.id, expectedGeneration: intent.generation,
        targetDir: intent.targetDir, handoverId: intent.id,
      }, controller.signal);
      if (current()) recordReceipt(intent, receipt);
    } catch (err) {
      if (current() && err instanceof ApiError &&
          ["unauthorized", "origin_denied", "capability_denied", "reply_authority_changed"].includes(err.code)) {
        handleError(err);
      }
    } finally {
      // A conflict, a lost acknowledgement or a malformed response all
      // require the same read. Only the original operation may release busy.
      if (current()) {
        handoverRequest.current = null;
        setSending(false);
        load();
      }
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
      {error && authorityCurrent && (
        <p className="error" role="alert" data-testid="mobile-orch-error">
          {error}
        </p>
      )}
      {(statusMsg || handoverMessage) && authorityCurrent && (
        <p role="status" data-testid="mobile-orch-status">
          {statusMsg || handoverMessage}
        </p>
      )}
      {memoryOnly && <p role="alert">设备加密存储不可用，草稿仅在当前页面保留。</p>}
      {legacyDrafts && <p role="alert">旧版草稿未绑定配对设备，已保留原数据但不自动读取，请由原持有人核对处理。</p>}
      {online && (!synced || !authorityCurrent) && <button type="button" disabled={sending} onClick={load}>重新同步</button>}
      {data && !caps.reply && <p role="status" className="security-note">此设备仅可查看问题，未授予答复权限。</p>}
      {!online && (
        <p className="security-note" data-testid="mobile-orch-offline-guard">
          离线可编辑草稿，重新连接后需核对目标并手动提交。
        </p>
      )}
      {unmatchedDrafts.length > 0 && (
        <div className="card" data-testid="mobile-orch-local-drafts">
          <strong>本机未核对草稿</strong>
          <p className="security-note">只显示此配对保存的答复文字，原问题尚未核对。请连接后查看原目标；这里不可发送。</p>
          {unmatchedDrafts.map(([id, draft]) => (
            <article key={id} className="card">
              <label>未核对的答复草稿（版本 {draft.revision}）
                <textarea
                  data-testid={`mobile-orch-local-draft-${id}`}
                  rows={2}
                  value={draft.text}
                  disabled={sending || (online && !synced)}
                  onChange={(e) => updateLocalDraft(id, { ...draft, text: e.target.value })}
                />
              </label>
              <button type="button" data-testid={`mobile-orch-local-discard-${id}`}
                disabled={sending || (online && !synced)} onClick={() => updateLocalDraft(id, null)}>
                丢弃本机草稿
              </button>
            </article>
          ))}
        </div>
      )}

      {roots.length > 0 && caps.operate && (
        <div className="heading-actions">
          <label htmlFor="mobile-orch-workspace-select">授权工作区根目录</label>
          <select
            id="mobile-orch-workspace-select"
            data-testid="mobile-orch-workspace-select"
            value={root}
            disabled={sending}
            onChange={(e) => { setSelectedRoot(e.target.value); setFolder(""); setStatusMsg(""); setHandoverMessage(""); }}
          >
            {roots.map((root) => (
              <option key={root} value={root}>
                {root}
              </option>
            ))}
          </select>
          <label>工作区子目录
            <input data-testid="mobile-orch-folder" value={folder} disabled={sending}
              onChange={(event) => { setFolder(event.target.value); setStatusMsg(""); setHandoverMessage(""); }} />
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
            disabled={!caps.reply || Boolean(conflict(q)) || sending || (online && !synced)}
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

      {(data?.snapshot.runs ?? []).map((run, index) => (
        <div key={run.id} className="heading-actions" data-testid={`mobile-orch-run-${run.id}`}>
          <span id={`${label}-run-${index}`}>
            {run.projectId} · {run.objective} ({run.state})
          </span>
          {caps.operate && run.mobileHandover && (
            <span role="status" id={`${label}-result-${index}`} tabIndex={-1} data-testid="mobile-orch-handover-status">
              {handoverLabel(run.mobileHandover)}
              {" · "}{run.mobileHandover.targetDir}
            </span>
          )}
          {caps.operate && run.mobileHandover?.direction === "mobile" && run.mobileHandover.state === "pending" && <>
            <button type="button" className="primary" data-testid="mobile-orch-handover-accept"
              disabled={!online || !synced || sending} onClick={() => void handover(run, "handover_accept")}>接收手机接续</button>
            <button type="button" data-testid="mobile-orch-handover-reject"
              disabled={!online || !synced || sending} onClick={() => void handover(run, "handover_reject")}>拒绝手机接续</button>
          </>}
          {caps.operate && canWithdraw(run.mobileHandover) && (
            <button type="button" data-testid="mobile-orch-handover-withdraw"
              disabled={!online || !synced || sending}
              aria-describedby={`${label}-run-${index} ${label}-result-${index}`}
              onClick={event => void handover(run, "handover_withdraw", event.currentTarget)}>撤回桌面交接</button>
          )}
          {caps.operate && (
            <button
              type="button"
              data-testid={`mobile-orch-handover-${run.id}`}
              disabled={!online || !synced || sending || !effectiveTargetDir || run.mobileHandover?.state === "pending"}
              onClick={() => void handover(run, "handover")}
            >
              交接桌面
            </button>
          )}
        </div>
      ))}
    </section>
  );
}
