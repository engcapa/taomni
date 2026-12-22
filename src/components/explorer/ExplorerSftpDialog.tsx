import { Folder, Monitor, Server } from "lucide-react";
import { useMemo, useRef, useState, type KeyboardEvent } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useAppStore } from "../../stores/appStore";
import { useSessionStore } from "../../stores/sessionStore";
import { useSftpStore } from "../../stores/sftpStore";
import type { FolderNode } from "../sidebar/sessionTree/model";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { useExplorerLabels } from "./explorerLabels";
import { endpoint, sftpTargets, type SendFolders, type SftpTarget } from "./explorerSftp";

interface Props {
  paths: string[];
  send: SendFolders;
  onClose: () => void;
  opener?: HTMLElement | null;
}

function navigateTargets(event: KeyboardEvent<HTMLDivElement>) {
  if (event.nativeEvent.isComposing || event.altKey || event.ctrlKey || event.metaKey) return;
  const row = event.target as HTMLElement;
  const rows = Array.from(event.currentTarget.querySelectorAll<HTMLElement>("button, summary"))
    .filter((item) => item.getClientRects().length);
  const index = rows.indexOf(row);
  if (index < 0) return;
  const folder = row.closest("details");
  let next: HTMLElement | undefined;
  switch (event.key) {
    case "Home": next = rows[0]; break;
    case "End": next = rows.at(-1); break;
    case "ArrowDown": next = rows[index + 1]; break;
    case "ArrowUp": next = rows[index - 1]; break;
    case "ArrowRight":
      if (folder && row.tagName === "SUMMARY") {
        if (!folder.open) folder.open = true;
        else next = rows[index + 1];
      }
      break;
    case "ArrowLeft":
      if (folder && row.tagName === "SUMMARY" && folder.open) folder.open = false;
      else next = (row.tagName === "SUMMARY" ? folder?.parentElement?.closest("details") : folder)
        ?.querySelector("summary") ?? undefined;
      break;
    default: return;
  }
  event.preventDefault();
  next?.focus();
}

function SavedSessions({ node, choose }: { node: FolderNode; choose: (target: SftpTarget) => void }) {
  return <>
    {node.folders.map((folder) => <details key={folder.path} open>
      <summary className="cursor-pointer rounded px-2 py-1 hover:bg-[var(--taomni-hover)]">
        <Folder className="mx-1 inline size-4" aria-hidden />{folder.name}
      </summary>
      <div className="pl-4"><SavedSessions node={folder} choose={choose} /></div>
    </details>)}
    {node.sessions.map((session) => <Button key={session.id} variant="ghost"
      className="w-full justify-start gap-2" data-testid="explorer-sftp-saved" data-session-id={session.id}
      title={`${session.name} · ${endpoint(session)}`} onClick={() => choose({ kind: "saved", session })}>
      <Server aria-hidden className="size-4 shrink-0" />
      <span className="truncate">{session.name || session.host}</span>
      <span className="ml-auto truncate text-ui-small text-[var(--taomni-text-muted)]">{endpoint(session)}</span>
    </Button>)}
  </>;
}

export function ExplorerSftpDialog({ paths, send, onClose, opener }: Props) {
  const label = useExplorerLabels();
  const tabs = useAppStore((state) => state.tabs);
  const { sessions, loading, loadError, loadSessions } = useSessionStore();
  const [query, setQuery] = useState("");
  const [error, setError] = useState("");
  const pending = useRef(false);
  const { open, tree } = useMemo(() => sftpTargets(tabs, sessions, query), [tabs, sessions, query]);
  const title = label("发送到 SFTP", "Send to SFTP");

  async function choose(target: SftpTarget) {
    if (pending.current) return;
    pending.current = true;
    setError("");
    const name = target.kind === "open" ? target.tab.title : target.session.name;
    const address = endpoint(target.kind === "open" ? target.tab.ssh : target.session);
    const remote = (target.kind === "open" && target.remoteDir) || label("远端主目录", "Remote home folder");
    const action = target.kind === "open"
      ? label("打开 SFTP 侧栏并上传", "Open the SFTP sidebar and upload")
      : label("打开独立 SFTP 窗口并上传", "Open a separate SFTP window and upload");
    try {
      const ok = await confirmAppDialog({
        title,
        message: [
          label(`${action} ${paths.length} 个文件夹？`, `${action} ${paths.length} ${paths.length === 1 ? "folder" : "folders"}?`),
          `${name} · ${address}`, remote, ...paths,
          label("目标目录中的同名文件可能被覆盖。", "Files with matching names may be overwritten."),
        ].join("\n"),
        confirmLabel: label("发送", "Send"),
      });
      if (!ok || opener?.isConnected === false) return;
      const current = target.kind === "open"
        ? useAppStore.getState().tabs.some((tab) => tab.id === target.tab.id && tab.ssh === target.tab.ssh)
        : useSessionStore.getState().sessions.includes(target.session);
      if (!current) {
        setError(label("会话已关闭或已更改，请重新选择。", "Session closed or changed. Select a destination again."));
        return;
      }
      send(target, paths);
      onClose();
    } catch (reason) {
      setError(String(reason));
    } finally {
      pending.current = false;
    }
  }

  return <Modal title={title} testId="explorer-sftp-dialog" initialFocus="input" returnFocus={opener}
    onCancel={onClose} footer={<Button data-testid="explorer-sftp-cancel" onClick={onClose}>
      {label("取消", "Cancel")}
    </Button>}>
    <div className="flex flex-col gap-2 text-ui-body">
      <p className="truncate" title={paths.join("\n")}>
        {label(`已选 ${paths.length} 个文件夹`, `${paths.length} selected`)} · {paths.join(", ")}
      </p>
      {error && <p role="alert" className="text-ui-danger">{error}</p>}
      <h3 className="font-semibold">{label("已打开的 SSH 会话", "Open SSH sessions")}</h3>
      <div className="max-h-[20vh] overflow-auto" onKeyDown={navigateTargets}>
        {!open.length && <p>{label("没有可用的 SSH 标签页", "No available SSH tabs")}</p>}
        {open.map((tab) => <Button key={tab.id} variant="ghost" data-testid="explorer-sftp-open"
          data-tab-id={tab.id} className="w-full justify-start gap-2" title={`${tab.title} · ${endpoint(tab.ssh)}`}
          onClick={() => {
            const attached = useSftpStore.getState().sessions[`attached-${tab.id}`];
            void choose({ kind: "open", tab, remoteDir: (attached?.attached && attached.remote.path) || null });
          }}>
          <Monitor aria-hidden className="size-4 shrink-0" />
          <span className="truncate">{tab.title}</span>
          <span className="ml-auto truncate text-ui-small text-[var(--taomni-text-muted)]">{endpoint(tab.ssh)}</span>
        </Button>)}
      </div>
      <label className="font-semibold" htmlFor="explorer-sftp-search">
        {label("未打开的 SSH 会话", "Saved SSH sessions")}
      </label>
      <input id="explorer-sftp-search" data-testid="explorer-sftp-search" className="taomni-input w-full"
        placeholder={label("搜索会话、分组、主机或用户名", "Search by session, group, host or username")}
        value={query} onChange={(event) => setQuery(event.target.value)} />
      <div className="max-h-[32vh] overflow-auto" onKeyDown={navigateTargets}>
        {loadError && <div role="alert">{loadError} <Button onClick={() => void loadSessions()}>
          {label("重试", "Retry")}
        </Button></div>}
        {!loadError && !tree.sessions.length && !tree.folders.length && <p role="status">
          {loading ? label("正在加载…", "Loading…") : label("没有匹配的会话", "No matching sessions")}
        </p>}
        <SavedSessions node={tree} choose={choose} />
      </div>
    </div>
  </Modal>;
}
