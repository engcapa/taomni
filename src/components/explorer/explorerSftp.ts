import type { SftpPendingUploadRequest } from "../filebrowser/browser/types";
import { createContext } from "react";
import type { SessionConfig } from "../../lib/ipc";
import { sshBrowserMode } from "../../lib/sshSessionOptions";
import { parseSessionOptions } from "../../lib/terminalProfile";
import type { Tab } from "../../types";
import { buildSessionTree, filterSessions } from "../sidebar/sessionTree/model";

type SshTab = Tab & { ssh: NonNullable<Tab["ssh"]> };
export type SftpTarget =
  | { kind: "open"; tab: SshTab; remoteDir: SftpPendingUploadRequest["remoteDir"] }
  | { kind: "saved"; session: SessionConfig };

export type SendToSftp = (target: SftpTarget, paths: string[]) => void;
export const ExplorerSftpContext = createContext<SendToSftp | null>(null);

export function sftpTargets(tabs: Tab[], sessions: SessionConfig[], query: string) {
  const open = tabs.filter((tab): tab is SshTab => tab.type === "terminal" && !!tab.ssh);
  const ids = new Set(open.map((tab) => tab.sessionId ?? tab.ssh.sessionId));
  const saved = sessions.filter((s) => s.session_type === "SSH" && !ids.has(s.id));
  return {
    open: open.filter((tab) => sshBrowserMode(parseSessionOptions(tab.ssh.optionsJson).sshBrowser) !== "disabled"),
    tree: buildSessionTree(filterSessions(saved, query), []),
  };
}

export function endpoint({ username, host, port }: Pick<SessionConfig, "username" | "host" | "port">) {
  return `${username ?? "root"}@${host}:${port}`;
}
