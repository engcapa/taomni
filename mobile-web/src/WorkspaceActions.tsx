import { useState } from "react";
import { request, errorText, type Instance } from "./api";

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
  const [head, setHead] = useState("");
  const [authorName, setName] = useState("");
  const [authorEmail, setEmail] = useState("");
  const [commitMessage, setMessage] = useState("");
  const [paths, setPaths] = useState("");
  const [result, setResult] = useState("");
  const [error, setError] = useState("");
  const files = paths.split("\n").filter(Boolean);
  const valid = files.length && files.every((f) => !f.startsWith("/") && !f.includes("\\") &&
    f.split("/").every((part) => part && ![".", "..", ".git"].includes(part)));
  const run = async (action: "create" | "clone" | "inspect" | "commit") => {
    if (disabled) return;
    setSending(true);
    setError("");
    setResult("");
    setHead("");
    try {
      const res = await request<{ action: string; headOid?: string; committedFiles?: string[] }>(
        instance, "/orchestration/workspace", {
          action, targetDir: target, expectedGeneration: generation,
          ...(action === "clone" ? { repoUrl: repoUrl.trim() } : {}),
          ...(action === "commit" ? { authorName, authorEmail, commitMessage, files, expectedHeadOid: head } : {}),
        });
      if (res.action !== action || (["inspect", "commit"].includes(action) && !res.headOid)) {
        throw new Error("工作区回执不完整，请刷新后核对。");
      }
      if (action === "inspect") setHead(res.headOid!);
      if (action === "commit") {
        setResult("已提交 " + res.headOid + " · " + res.committedFiles?.join("、"));
        setMessage("");
        setPaths("");
      }
      if (action === "create" || action === "clone") setResult("已准备工作区 " + target);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setSending(false);
    }
  };

  return <details data-testid="mobile-orch-workspace-actions">
    <summary>管理工作区 · {target}</summary>
    <fieldset disabled={disabled}>
      <button type="button" data-testid="mobile-orch-create" onClick={() => void run("create")}>新建 Git 仓库</button>
      <p>可克隆授权目录内的仓库{origins.length > 0 && "或 " + origins.join("、")}</p>
      <label>仓库地址<input value={repoUrl} onChange={(e) => setRepoUrl(e.target.value)} /></label>
      <button type="button" data-testid="mobile-orch-clone" disabled={!repoUrl.trim()}
        onClick={() => void run("clone")}>克隆到此目录</button>
      <button type="button" data-testid="mobile-orch-inspect" onClick={() => void run("inspect")}>读取提交基线</button>
      {head && <>
        <p>HEAD · {head}</p>
        <label>作者<input value={authorName} onChange={(e) => setName(e.target.value)} /></label>
        <label>邮箱<input type="email" value={authorEmail} onChange={(e) => setEmail(e.target.value)} /></label>
        <label>提交说明<input value={commitMessage} onChange={(e) => setMessage(e.target.value)} /></label>
        <label>相对路径，每行一个文件<textarea value={paths} onChange={(e) => setPaths(e.target.value)} /></label>
        <button type="button" data-testid="mobile-orch-commit"
          disabled={!valid || !authorName.trim() || !authorEmail.trim() || !commitMessage.trim()}
          onClick={() => void run("commit")}>仅提交以上文件</button>
      </>}
    </fieldset>
    {result && <p role="status">{result}</p>}
    {error && <p role="alert">{error}</p>}
  </details>;
}
