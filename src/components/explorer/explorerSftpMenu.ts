import { confirmAppDialog } from "../../lib/appDialogs";
import { useAppStore } from "../../stores/appStore";
import { useSftpStore } from "../../stores/sftpStore";
import type { MenuItem } from "../ContextMenu";
import { endpoint, sftpTargets, type SendToSftp, type SftpTarget } from "./explorerSftp";

type Label = (zh: string, en: string) => string;
type OpenTarget = Extract<SftpTarget, { kind: "open" }>;

export function sftpDestinations(cwd: string | undefined, home: string | null | undefined, label: Label) {
  const paths = [home, cwd].filter((path): path is string => !!path);
  // Use remote evidence only. Windows OpenSSH can expose /C:/ paths and
  // Git Bash can report /c/... while connected from a Unix desktop.
  const unix = paths.some((path) => path.startsWith("/"))
    && !paths.some((path) => /^(?:\/?[A-Za-z]:|\/\/|\\\\|\/[a-zA-Z](?:\/|$))/.test(path));
  const items: { label: string; testId: string; remoteDir: OpenTarget["remoteDir"]; disabled?: boolean }[] = [
    {
      label: label("终端当前目录", "Terminal folder") + " · " + (cwd || label("未知", "Unknown")),
      testId: "explorer-sftp-terminal", remoteDir: cwd ? { kind: "terminal", cwd } : null, disabled: !cwd,
    },
    {
      label: label("SFTP 默认目录", "SFTP default folder") + (home ? " · " + home : " · ~"),
      testId: "explorer-sftp-home", remoteDir: home || { kind: "home" },
    },
  ];
  if (unix) items.push({ label: "/tmp", testId: "explorer-sftp-tmp", remoteDir: "/tmp" });
  items.push({ label: label("其他目录…", "Other…"), testId: "explorer-sftp-other", remoteDir: null });
  return items;
}

export function openSftpMenus(paths: string[], label: Label, send: SendToSftp,
  notify: (error: string) => void, busy: boolean): MenuItem[] {
  const { tabs, cwdByTab } = useAppStore.getState();
  const { sessions } = useSftpStore.getState();
  const { open } = sftpTargets(tabs, [], "");
  return open.map((tab) => {
    const name = `${tab.title} · ${endpoint(tab.ssh)}`;
    const session = sessions[`attached-${tab.id}`];
    const home = session?.attached ? session.homeDir : null;
    const destinations = sftpDestinations(cwdByTab[tab.id], home, label);
    async function choose(item: typeof destinations[number]) {
      if (item.disabled || busy) return;
      const { remoteDir } = item;
      if (remoteDir !== null) {
        const confirmed = await confirmAppDialog({
          title: label("发送到 SFTP", "Send to SFTP"),
          message: [
            name, item.label, ...paths,
            label("目标目录中的同名文件可能被覆盖。", "Files with matching names may be overwritten."),
          ].join("\n"),
          confirmLabel: label("上传", "Upload"),
        });
        if (!confirmed) return;
      }
      if (!useAppStore.getState().tabs.some((current) => current.id === tab.id && current.ssh === tab.ssh)) {
        notify(label("会话已关闭或已更改，请重新选择。", "Session closed or changed. Select a destination again."));
        return;
      }
      send({ kind: "open", tab, remoteDir }, paths);
    }
    return {
      label: label(`发送到 ${tab.title}`, `Send to ${tab.title}`),
      title: name, testId: "explorer-sftp-session", disabled: busy,
      disabledReason: label("正在处理文件", "File operation in progress"),
      children: destinations.map((item) => ({
        label: item.label, title: item.label, testId: item.testId, disabled: item.disabled,
        disabledReason: item.disabled ? label("终端未报告当前目录", "Terminal has not reported its folder") : undefined,
        onClick: () => void choose(item).catch((error) => notify(String(error))),
      })),
    };
  });
}
