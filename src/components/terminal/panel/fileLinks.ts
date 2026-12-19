import type { ILink, Terminal } from "@xterm/xterm";
import { openExplorer } from "../../../lib/explorer/openExplorer";
import { openFile } from "../../../lib/openFile";
import { fileOpenWorkspaceForTab } from "../../../lib/fileOpenContext";
import { findFilePathLinks, parseFilePathLink, type FilePathLink } from "../../../lib/filePathLinks";
import { effectiveFileType, sftpOpenPath, sftpStat } from "../../../lib/sftp";
import { getLocale } from "../../../lib/i18n";
import { getAppPlatform } from "../../../lib/runtime";
import { normalizeLocalStartCwd } from "../../../lib/terminalCwd";
import type { TerminalSessionLifecycleContext } from "./sessionContracts";

/** xterm provider lifetime follows its terminal, not the current visible tab. */
export function installTerminalFileLinks(term: Terminal, context: TerminalSessionLifecycleContext): { dispose: () => void } {
  const disposable = term.registerLinkProvider({
    provideLinks(y, callback) {
      // Local file path recognition and hover tracking apply ONLY to local terminals, never SSH/remote.
      if (!context.isLocalRef.current) {
        hovered.delete(term);
        callback(undefined);
        return;
      }
      const row = term.buffer.active.getLine(y - 1);
      if (!row) { callback(undefined); return; }
      const text = row.translateToString(true);
      // Map UTF-16 indices back to terminal columns (wide CJK and surrogate pairs).
      const cells: number[] = [];
      let stringOffset = 0;
      for (let column = 0; column < term.cols; column += 1) {
        const cell = row.getCell(column);
        if (!cell || cell.getWidth() === 0) continue;
        const chars = cell.getChars() || " ";
        for (let index = 0; index < chars.length; index += 1) cells[stringOffset++] = column + 1;
      }
      const cwd = context.latestCwdRef.current;
      const links: ILink[] = findFilePathLinks(text, cwd).map((link) => ({
        text: link.text,
        range: { start: { x: cells[link.start] ?? link.start + 1, y }, end: { x: cells[link.end - 1] ?? link.end, y } },
        // Opening is right-click context-menu only; suppress clickable pointer/underline decorations.
        decorations: { pointerCursor: false, underline: false },
        activate: () => {},
        hover: () => {
          if (context.isLocalRef.current) hovered.set(term, link);
        },
        leave: () => { if (hovered.get(term) === link) hovered.delete(term); },
      }));
      callback(links.length ? links : undefined);
    },
  });
  return {
    dispose: () => {
      hovered.delete(term);
      disposable.dispose();
    },
  };
}

const hovered = new WeakMap<Terminal, FilePathLink>();

export function terminalPathMenu(term: Terminal | null, selection: string, cwd: string | null,
  tabId: string | undefined, report: (message: string) => void) {
  const link = selection.trim() ? parseFilePathLink(selection, cwd) : term && hovered.get(term);
  if (!link) return [];
  const zh = getLocale().startsWith("zh");
  const open = async (system = false) => {
    const path = normalizeLocalStartCwd(link.path, getAppPlatform());
    const type = path && effectiveFileType(await sftpStat("", path, "local"));
    if (!path || (type !== "file" && type !== "dir")) {
      throw new Error(zh ? "不是本地文件或目录" : "Not a local file or directory");
    }
    if (system) return sftpOpenPath(path);
    if (type === "dir") return openExplorer(path);
    await openFile(path, { context: "terminal-link", mode: "taomni",
      workspaceId: tabId ? fileOpenWorkspaceForTab(tabId) : undefined, line: link.line });
  };
  return [{
    label: zh ? "使用 Taomni 打开" : "Open with Taomni",
    testId: "terminal-context-open-file",
    onClick: () => void open().catch((error) => report(String(error))),
  }, {
    label: zh ? "使用系统默认应用打开" : "Open with system default app",
    testId: "terminal-context-open-system",
    onClick: () => void open(true).catch((error) => report(String(error))),
  }];
}
