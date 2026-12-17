import type { Terminal } from "@xterm/xterm";
import { useState } from "react";
import { File, Folder, Link, Loader2, FileQuestion } from "lucide-react";
import { Modal } from "../../ui/Modal";
import { useViewerLabels } from "../../viewer/viewerLabels";
import { openExplorer } from "../../../lib/explorer/openExplorer";
import { openFile } from "../../../lib/openFile";
import { fileOpenWorkspaceForTab } from "../../../lib/fileOpenContext";
import { effectiveFileType, openExternalUrl, sftpStat } from "../../../lib/sftp";
import { getAppPlatform } from "../../../lib/runtime";
import { normalizeLocalStartCwd } from "../../../lib/terminalCwd";
import type { ViewportLink } from "./viewportLinks";

export interface LinkSnapshot {
  links: ViewportLink[];
  terminal: Terminal;
  tabId?: string;
  cwd: string | null;
  reveal?: (path: string, cwd: string | null) => void;
}

export function ViewportLinksDialog({ snapshot, close }: { snapshot: LinkSnapshot; close: () => void }) {
  const label = useViewerLabels();
  const [busy, setBusy] = useState<number>();
  const [error, setError] = useState("");
  const { terminal, links, reveal, tabId, cwd } = snapshot;
  const open = async (link: ViewportLink, index: number) => {
    if (busy !== undefined) return;
    setBusy(index);
    setError("");
    try {
      if (link.kind === "url") await openExternalUrl(link.path);
      else if (reveal) reveal(link.path, cwd);
      else {
        const path = normalizeLocalStartCwd(link.path, getAppPlatform());
        if (!path) throw new Error(label("无效的本地路径", "Invalid local path"));
        const entry = await sftpStat("", path, "local");
        if (effectiveFileType(entry) === "dir") await openExplorer(path);
        else await openFile(path, { context: "terminal-link", mode: "taomni", line: link.line,
          workspaceId: tabId ? fileOpenWorkspaceForTab(tabId) : undefined });
      }
      close();
    } catch (reason) {
      setBusy(undefined);
      setError(String(reason));
    }
  };
  const cancel = label("关闭", "Close");
  return <Modal title={label("可视区中的路径和链接", "Paths and links in view")} testId="terminal-links-dialog"
    initialFocus={links.length ? "[data-terminal-target]" : "[data-links-close]"}
    returnFocus={terminal.textarea} size="wide" onCancel={() => { if (busy === undefined) close(); }}
    footer={<button type="button" className="taomni-btn" data-links-close data-testid="terminal-links-close" disabled={busy !== undefined} onClick={close}>{cancel}</button>}>
    {!links.length && <p role="status">{label("当前可视区没有可识别的路径或链接。", "No paths or links found in view.")}</p>}
    {links.map((link, index) => {
      const Icon = busy === index ? Loader2 : { file: File, directory: Folder, url: Link, path: FileQuestion }[link.kind];
      return <button key={index} type="button" className="taomni-btn flex w-full items-center gap-2 text-left"
        data-testid={index === 0 ? "terminal-links-first" : "terminal-links-item"}
        data-variant="ghost" data-terminal-target={link.kind} disabled={busy !== undefined} aria-busy={busy === index}
        title={link.path} onClick={() => void open(link, index)}>
        <Icon className={busy === index ? "size-4 shrink-0 animate-spin" : "size-4 shrink-0"} />
        <span className="whitespace-normal break-all">{link.text}</span>
      </button>;
    })}
    {error && <div role="alert" className="text-ui-danger">{error}</div>}
  </Modal>;
}
