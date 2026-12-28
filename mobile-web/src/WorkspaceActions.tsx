import { useEffect, useRef, useState } from "react";
import { ApiError, request, errorText, type Instance } from "./api";

interface CloneReceipt {
  action: "cloneJob";
  operationId: string | null;
  status: "idle" | "running" | "cancelling" | "succeeded" | "cancelled" | "failed" | "unknown";
  error?: string | null;
  cleanupPending?: boolean;
  destinationExists?: boolean;
}

interface CommitReceipt {
  action: "commitJob";
  operationId: string | null;
  status: CloneReceipt["status"];
  targetDir?: string;
  error?: string | null;
  result?: { headOid: string; committedFiles: string[]; authorName: string; authorEmail: string };
  publication?: { worktreeId?: string; branchRef: string; expectedHeadOid: string; candidateHeadOid: string; indexBeforeSha256?: string | null; indexAfterSha256: string };
}

function unresolved(status: CloneReceipt["status"] | "checking") {
  return ["running", "cancelling", "unknown", "checking"].includes(status);
}

function savedClone(key: string) {
  try { return sessionStorage.getItem(key); } catch { return null; }
}

function rememberClone(key: string, id: string | null) {
  try {
    if (id) sessionStorage.setItem(key, id);
    else sessionStorage.removeItem(key);
  } catch { /* The host receipt remains queryable by target. */ }
}

interface Props {
  instance: Instance;
  generation: string;
  target: string;
  origins: string[];
  disabled: boolean;
  setSending: (value: boolean) => void;
}

export function WorkspaceActions({ instance, generation, target, origins, disabled, setSending }: Props) {
  const [repoUrl, setRepoUrl] = useState("");
  const [baseline, setBaseline] = useState<{ headOid: string; branchRef: string; worktreeId: string } | null>(null);
  const [publication, setPublication] = useState<CommitReceipt["publication"]>();
  const [authorName, setName] = useState("");
  const [authorEmail, setEmail] = useState("");
  const [commitMessage, setMessage] = useState("");
  const [paths, setPaths] = useState("");
  const [result, setResult] = useState("");
  const [error, setError] = useState("");
  const cloneKey = JSON.stringify(["mobile-clone", instance.id, instance.deviceId, generation, target]);
  const [operationId, setOperationId] = useState(() => savedClone(cloneKey));
  const [cloneState, setCloneState] = useState<CloneReceipt["status"] | "checking">(
    operationId ? "checking" : "idle",
  );
  const pendingClone = unresolved(cloneState);
  // Keep the opaque ID across a Core generation change; status is bound to
  // this pairing and target by the host, not to the old execution authority.
  const commitKey = JSON.stringify(["mobile-commit", instance.id, instance.deviceId, target]);
  const [commitId, setCommitId] = useState(() => savedClone(commitKey));
  const [commitState, setCommitState] = useState<CommitReceipt["status"] | "checking">(commitId ? "checking" : "idle");
  const pendingCommit = unresolved(commitState);
  const alive = useRef(true);
  const busy = useRef(false);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (busy.current) setSending(false);
    };
  }, [setSending]);
  const applyClone = (receipt: CloneReceipt, expected?: string | null) => {
    if (receipt.action !== "cloneJob" || (expected && receipt.operationId !== expected) ||
        !["idle", "running", "cancelling", "succeeded", "cancelled", "failed", "unknown"].includes(receipt.status)) {
      throw new Error("克隆回执不完整，请核对结果。");
    }
    if (!alive.current) return;
    if (receipt.status === "idle") {
      // A live exact status receipt confirmed there is no unresolved host
      // intent. Retire only that ID; a deliberate new start requires a click.
      if (!expected || savedClone(cloneKey) === expected) rememberClone(cloneKey, null);
      setOperationId(null);
    } else if (receipt.operationId) {
      rememberClone(cloneKey, receipt.operationId);
      setOperationId(receipt.operationId);
    }
    setCloneState(receipt.status);
    switch (receipt.status) {
      case "idle": setResult(receipt.destinationExists === true ? "此目录没有待核对的克隆任务；目录已存在，请先读取当前提交基线。" : "此目录没有已知克隆任务。"); break;
      case "running": setResult("正在克隆 " + target); break;
      case "cancelling": setResult("正在停止克隆进程…"); break;
      case "succeeded": setResult(receipt.destinationExists === false
        ? "此前已完成克隆，但当前目录已不存在。请重新核对。" : "已准备工作区 " + target); break;
      case "cancelled": setResult("已取消克隆。"); break;
      case "failed": setResult("克隆失败。"); break;
      case "unknown": setResult("克隆结果尚未确定，不能重新启动。请核对状态或在桌面确认。"); break;
    }
    setError([
      receipt.error ? errorText(new ApiError(receipt.error)) : "",
      receipt.cleanupPending ? "暂存目录清理尚未确认。" : "",
    ].filter(Boolean).join(" "));
  };

  // The client holds only the opaque operation ID: the Core owns network,
  // cancellation, durable result and exact authorization. Polling never
  // retransmits a clone, including after component remount/reconnect.
  useEffect(() => {
    if (!operationId || disabled || !pendingClone) return;
    const abort = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      try {
        const receipt = await request<CloneReceipt>(instance, "/orchestration/workspace", {
          action: "clone_status", targetDir: target, expectedGeneration: generation, operationId,
        }, abort.signal);
        if (abort.signal.aborted) return;
        applyClone(receipt, operationId);
        if (receipt.status === "running" || receipt.status === "cancelling") {
          timer = setTimeout(() => void poll(), 1500);
        }
      } catch (error) {
        if (!abort.signal.aborted) {
          setCloneState("unknown");
          setError(errorText(error));
        }
      }
    };
    timer = setTimeout(() => void poll(), 300);
    return () => { abort.abort(); clearTimeout(timer); };
  }, [operationId, disabled, pendingClone, generation, target, instance.endpoint, instance.token]);

  const cloneAction = async (action: "clone" | "clone_status" | "clone_cancel") => {
    if (disabled || busy.current) return;
    busy.current = true;
    setSending(true);
    setError("");
    setBaseline(null);
    let id = operationId;
    try {
      if (action === "clone") {
        id = crypto.randomUUID();
        rememberClone(cloneKey, id);
        setOperationId(id);
        setCloneState("checking");
        setResult("正在确认克隆任务…");
      }
      const receipt = await request<CloneReceipt>(instance, "/orchestration/workspace", {
        action, targetDir: target, expectedGeneration: generation,
        ...(id ? { operationId: id } : {}),
        ...(action === "clone" ? { repoUrl: repoUrl.trim() } : {}),
      });
      applyClone(receipt, id);
    } catch (err) {
      if (!alive.current) return;
      // A definite HTTP rejection was not an accepted start. Network or
      // invalid-response failures are ambiguous: retain the ID, never replay.
      if (action === "clone" && err instanceof ApiError &&
          !["connection_failed", "invalid_api_response", "request_failed", "clone_receipt_unavailable", "workspace_outcome_unresolved"].includes(err.code)) {
        rememberClone(cloneKey, null);
        setOperationId(null);
        setCloneState("failed");
        setResult("克隆请求未被接受。");
      } else if (id) {
        setCloneState("unknown");
        setResult("克隆结果尚未确定，请核对状态。");
      }
      setError(errorText(err));
    } finally {
      busy.current = false;
      if (alive.current) setSending(false);
    }
  };
  const files = paths.split("\n").filter(Boolean);
  const valid = files.length && files.every((f) => !f.startsWith("/") && !f.includes("\\") &&
    f.split("/").every((part) => part && ![".", "..", ".git"].includes(part)));
  const applyCommit = (receipt: CommitReceipt, expected?: string | null) => {
    if (receipt.action !== "commitJob" || (expected && receipt.operationId !== expected) ||
        (receipt.targetDir && receipt.targetDir !== target) ||
        !["idle", "running", "cancelling", "succeeded", "cancelled", "failed", "unknown"].includes(receipt.status) ||
        (receipt.status === "succeeded" && (!receipt.result?.headOid || !Array.isArray(receipt.result.committedFiles)))) {
      throw new Error("提交回执不完整，请核对结果。");
    }
    if (!alive.current) return;
    if (receipt.status === "idle") { rememberClone(commitKey, null); setCommitId(null); }
    else if (receipt.operationId) { rememberClone(commitKey, receipt.operationId); setCommitId(receipt.operationId); }
    setPublication(receipt.status === "unknown" ? receipt.publication : undefined);
    setCommitState(receipt.status);
    switch (receipt.status) {
      case "idle": setResult("此目录没有待核对的提交任务。"); break;
      case "running": setResult("正在提交指定文件…"); break;
      case "cancelling": setResult("正在停止提交进程…"); break;
      case "succeeded": setResult("已提交 " + receipt.result!.headOid + " · " + receipt.result!.committedFiles.join("、")); setMessage(""); setPaths(""); break;
      case "failed": setResult("提交未完成。请重新读取基线。"); break;
      case "cancelled": setResult("已取消提交。请重新读取基线。"); break;
      case "unknown": setResult("提交结果尚未确定，不能重复提交。请核对回执或在桌面确认。" + (receipt.publication?.candidateHeadOid ? " 候选提交：" + receipt.publication.candidateHeadOid + " · " + receipt.publication.branchRef : "")); break;
    }
    setError(receipt.error ? errorText(new ApiError(receipt.error)) : "");
  };
  useEffect(() => {
    if (!commitId || disabled || !pendingCommit) return;
    const abort = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      try {
        const receipt = await request<CommitReceipt>(instance, "/orchestration/workspace", {
          action: "commit_status", targetDir: target, expectedGeneration: generation, operationId: commitId,
        }, abort.signal);
        if (abort.signal.aborted) return;
        applyCommit(receipt, commitId);
        if (["running", "cancelling"].includes(receipt.status)) timer = setTimeout(() => void poll(), 1500);
      } catch (err) {
        if (!abort.signal.aborted) { setCommitState("unknown"); setError(errorText(err)); }
      }
    };
    timer = setTimeout(() => void poll(), 300);
    return () => { abort.abort(); clearTimeout(timer); };
  }, [commitId, disabled, pendingCommit, generation, target, instance.endpoint, instance.token]);

  const commitAction = async (action: "commit" | "commit_status" | "commit_cancel" | "commit_reconcile") => {
    if (disabled || busy.current || (action === "commit" && (pendingCommit || !baseline))) return;
    busy.current = true; setSending(true); setError("");
    let id = commitId;
    try {
      if (action === "commit") {
        id = crypto.randomUUID(); rememberClone(commitKey, id); setCommitId(id); setCommitState("checking");
        setResult("正在确认提交任务…"); setBaseline(null);
      }
      const receipt = await request<CommitReceipt>(instance, "/orchestration/workspace", {
        action, targetDir: target, expectedGeneration: generation, ...(id ? { operationId: id } : {}),
        ...(action === "commit" && baseline ? {
          authorName, authorEmail, commitMessage, files, expectedHeadOid: baseline.headOid,
          expectedBranchRef: baseline.branchRef, expectedWorktreeId: baseline.worktreeId,
        } : {}),
        ...(action === "commit_reconcile" ? { candidateHeadOid: publication?.candidateHeadOid } : {}),
      });
      applyCommit(receipt, id);
    } catch (err) {
      if (!alive.current) return;
      if (action === "commit" && err instanceof ApiError && err.code === "commit_outcome_unresolved") {
        // Discover the prior receipt, never replace it with a new intent.
        rememberClone(commitKey, null); setCommitId(null); setCommitState("unknown");
      } else if (action === "commit" && err instanceof ApiError &&
          !["connection_failed", "invalid_api_response", "request_failed", "commit_receipt_unavailable", "workspace_outcome_unresolved"].includes(err.code)) {
        rememberClone(commitKey, null); setCommitId(null); setCommitState("failed");
      } else { setCommitState("unknown"); }
      setResult("请核对提交回执后继续。"); setError(errorText(err));
    } finally { busy.current = false; if (alive.current) setSending(false); }
  };
  const run = async (action: "create" | "inspect") => {
    if (disabled || busy.current) return;
    busy.current = true; setSending(true); setError(""); setResult(""); setBaseline(null);
    try {
      const res = await request<{ action: string; targetDir: string; headOid: string; branchRef: string; worktreeId: string }>(instance, "/orchestration/workspace", {
        action, targetDir: target, expectedGeneration: generation,
      });
      if (!alive.current) return;
      if (res.action !== action || (action === "inspect" && (
        res.targetDir !== target || !res.headOid || !res.branchRef?.startsWith("refs/heads/") ||
        !/^[a-f0-9]{64}$/.test(res.worktreeId)
      ))) throw new ApiError("invalid_workspace_receipt");
      if (action === "inspect") setBaseline(res);
      if (action === "create") setResult("已准备工作区 " + target);
    } catch (err) { if (alive.current) setError(errorText(err)); }
    finally { busy.current = false; if (alive.current) setSending(false); }
  };

  return <details data-testid="mobile-orch-workspace-actions">
    <summary>管理工作区 · {target}</summary>
    <fieldset disabled={disabled}>
      <button type="button" data-testid="mobile-orch-create" disabled={pendingClone || pendingCommit} onClick={() => void run("create")}>新建 Git 仓库</button>
      <p>可克隆授权目录内的仓库{origins.length > 0 && "或 " + origins.join("、")}</p>
      <label>仓库地址<input value={repoUrl} disabled={pendingClone || pendingCommit} onChange={(e) => setRepoUrl(e.target.value)} /></label>
      <button type="button" data-testid="mobile-orch-clone"
        disabled={pendingCommit || cloneState === "cancelling" || cloneState === "checking"}
        onClick={() => void cloneAction(cloneState === "unknown" ? "clone_status" : pendingClone ? "clone_cancel" : repoUrl.trim() ? "clone" : "clone_status")}>
        {cloneState === "unknown" ? "核对克隆状态" : pendingClone ? "取消克隆" : repoUrl.trim() ? "克隆到此目录" : "核对克隆状态"}
      </button>
      <button type="button" data-testid="mobile-orch-inspect" disabled={pendingCommit}
        onClick={() => pendingClone ? void cloneAction("clone_status") : void run("inspect")}>
        {pendingClone ? "查询克隆回执" : "读取提交基线"}
      </button>
      <button type="button" data-testid="mobile-orch-commit-status" disabled={commitState === "checking"}
        onClick={() => void commitAction("commit_status")}>核对提交回执</button>
      {commitState === "running" && <button type="button" data-testid="mobile-orch-commit-cancel"
        onClick={() => void commitAction("commit_cancel")}>取消提交</button>}
      {commitState === "unknown" && commitId && publication?.candidateHeadOid && publication.worktreeId && <>
        <p>分支 {publication.branchRef} · 原提交 {publication.expectedHeadOid} · 候选提交 {publication.candidateHeadOid}</p>
        <p>仅在分支、工作树和暂存区全部符合原始或候选状态时结束任务。不会重试提交。</p>
        <button type="button" data-testid="mobile-orch-commit-reconcile"
          onClick={() => void commitAction("commit_reconcile")}>核验并结束未决提交</button>
      </>}
      {baseline && <>
        <p>分支 · {baseline.branchRef}</p>
        <p>HEAD · {baseline.headOid}</p>
        <label>作者<input value={authorName} onChange={(e) => setName(e.target.value)} /></label>
        <label>邮箱<input type="email" value={authorEmail} onChange={(e) => setEmail(e.target.value)} /></label>
        <label>提交说明<input value={commitMessage} onChange={(e) => setMessage(e.target.value)} /></label>
        <label>相对路径，每行一个文件<textarea value={paths} onChange={(e) => setPaths(e.target.value)} /></label>
        <button type="button" data-testid="mobile-orch-commit"
          disabled={pendingClone || pendingCommit || !valid || !authorName.trim() || !authorEmail.trim() || !commitMessage.trim()}
          onClick={() => void commitAction("commit")}>仅提交以上文件</button>
      </>}
    </fieldset>
    {result && <p role="status">{result}</p>}
    {error && <p role="alert">{error}</p>}
  </details>;
}
