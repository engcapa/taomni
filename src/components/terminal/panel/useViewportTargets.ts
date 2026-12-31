import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "../../../lib/runtime";
import { useEffect, useRef, useState } from "react";
import type { Terminal } from "@xterm/xterm";
import { openExplorer } from "../../../lib/explorer/openExplorer";
import { openFile } from "../../../lib/openFile";
import { writeText } from "../../../lib/clipboard";
import { openWebLink, type WebLinkTarget } from "../../../lib/webLinks/openWebLink";
import { effectiveFileType, parentPath, sftpStat } from "../../../lib/sftp";
import { revealAndWait } from "../../filebrowser/useFileReveal";
import { useViewerLabels } from "../../viewer/viewerLabels";
import { captureTerminalLinkOwner } from "./terminalLinkOwner";
import type { ViewportTarget } from "./viewportTargetParser";

export interface LinkSnapshot {
  id: string;
  links: ViewportTarget[];
  terminal: Terminal;
  workspaceId?: string;
  cwd: string | null;
  reveal?: (path: string, cwd: string | null, signal: AbortSignal) => void | Promise<void>;
}

export type OpenAction = WebLinkTarget | "new-tab" | "reveal";
export function copyValue(item: ViewportTarget) {
  return item.path + (item.line ? ":" + item.line + (item.column ? ":" + item.column : "") : "");
}

export function useViewportTargets(snapshot: LinkSnapshot, close: () => void) {
  const label = useViewerLabels();
  const lock = useRef<AbortController | null>(null);
  const [busy, setBusy] = useState<string>();
  const [links, setLinks] = useState(snapshot.links);
  const [owner] = useState(() => captureTerminalLinkOwner(snapshot.terminal));
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [status, setStatus] = useState("");
  const retries = useRef(new Map<string, OpenAction>());
  useEffect(() => {
    if (snapshot.reveal || !isTauriRuntime()) return;
    const paths = [...new Set(snapshot.links
      .filter((row) => row.kind !== "url" && !row.blocked && !/^[\\/]{2}/.test(row.path))
      .map((row) => row.path))].slice(0, 128);
    if (!paths.length) return;
    let disposed = false;
    // One bounded batch per snapshot. The native side skips network drives,
    // links and unknown mounts. Never overwrite a newer explicit stat.
    void invoke<("file" | "directory" | null)[]>("terminal_local_path_kinds", { paths }).then((kinds) => {
      if (disposed) return;
      const byPath = new Map(paths.map((path, index) => [path, kinds[index]]));
      setLinks((rows) => rows.map((row) => {
        const kind = byPath.get(row.path);
        return kind && !row.blocked && !retries.current.has(row.id) ? { ...row, kind } : row;
      }));
    }).catch(() => { /* Leave unverified paths available for explicit open. */ });
    return () => { disposed = true; };
  }, [snapshot]);

  const cancel = () => {
    lock.current?.abort();
    lock.current = null;
  };
  useEffect(() => cancel, []);

  async function run(id: string, work: (signal: AbortSignal) => Promise<void>) {
    if (lock.current) return;
    const controller = new AbortController();
    lock.current = controller;
    setBusy(id);
    setStatus("");
    try {
      await work(controller.signal);
    } finally {
      if (lock.current === controller) {
        lock.current = null;
        setBusy(undefined);
      }
    }
  }

  const copy = (items: ViewportTarget[], details?: string) => run("copy", async (signal) => {
    try {
      await writeText(details ?? items.map(copyValue).join("\n"));
      if (!signal.aborted) setStatus(label("已复制 " + items.length + " 项", "Copied " + items.length));
    } catch {
      if (!signal.aborted) setStatus(label("无法写入剪贴板，请重试。", "Could not write to the clipboard. Try again."));
    }
  });

  const open = (item: ViewportTarget, action = retries.current.get(item.id) ?? "default") =>
    run(item.id, async (signal) => {
      const { id, path, line, column } = item;
      if (item.blocked) return;
      retries.current.set(id, action);
      setErrors((old) => ({ ...old, [id]: "" }));
      try {
        if (item.kind === "url") {
          const target = action === "internal" || action === "system" ? action : "default";
          if (!owner.isValid()) return;
          const result = await openWebLink({
            href: path, source: "terminal", target, isValid: owner.isValid,
            signal: owner.signal ? AbortSignal.any([signal, owner.signal]) : signal,
          });
          if (!owner.isValid()) return;
          if (!result.ok) throw new Error("link-open-failed");
        } else if (snapshot.reveal) {
          await snapshot.reveal(path, snapshot.cwd, signal);
        } else {
          const entry = await sftpStat("", path, "local");
          if (signal.aborted) return;
          const type = effectiveFileType(entry);
          if (type !== "dir" && type !== "file") throw new Error("Unsupported path type");
          const directory = type === "dir";
          setLinks((old) => old.map((row) => row.id === id
            ? { ...row, kind: directory ? "directory" : "file" } : row));
          if (directory) {
            await openExplorer(path, { forceNew: action === "new-tab" });
          } else if (action === "reveal") {
            const tabId = await openExplorer(parentPath(path));
            if (!signal.aborted) await revealAndWait(tabId, "local", path, signal);
          } else {
            await openFile(path, {
              context: "terminal-link", mode: "taomni", workspaceId: snapshot.workspaceId,
              line, location: line ? { kind: "text", line, column: column ?? 1 } : undefined,
            });
          }
        }
        if (!signal.aborted) close();
      } catch (reason) {
        if (signal.aborted) return;
        const error = item.kind === "url" ? label("网址打开失败，请检查链接设置。", "Could not open the URL. Check link settings.")
          : snapshot.reveal ? label("无法在原会话中定位，请检查连接和路径。", "Check the original connection and remote path.")
          : /not found|no such|os error [23]\b|找不到|不存在|enoent/i.test(String(reason))
            ? label("找不到文件，请检查路径。", "File not found. Check the path.")
          : /denied|permission|eacces|拒绝/i.test(String(reason))
            ? label("没有访问权限。", "Permission denied.")
          : label("无法打开，请检查路径和权限。", "Could not open this path. Check permissions.");
        setErrors((old) => ({ ...old, [id]: error }));
      }
    });
  return { busy, links, errors, open, copy, status, cancel: () => { cancel(); close(); } };
}
