import type { ILink, Terminal } from "@xterm/xterm";
import { openFile } from "../../../lib/openFile";
import { fileOpenWorkspaceForTab } from "../../../lib/fileOpenContext";
import { findFilePathLinks, parseFilePathLink, type FilePathLink } from "../../../lib/filePathLinks";
import { effectiveFileType, sftpStat } from "../../../lib/sftp";
import { getLocale } from "../../../lib/i18n";
import { getAppPlatform } from "../../../lib/runtime";
import { normalizeLocalStartCwd } from "../../../lib/terminalCwd";
import type { TerminalSessionLifecycleContext } from "./sessionContracts";

/** xterm provider lifetime follows its terminal, not the current visible tab. */
export function installTerminalFileLinks(term: Terminal, context: TerminalSessionLifecycleContext): { dispose: () => void } {
  return term.registerLinkProvider({
    provideLinks(y, callback) {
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
        activate: () => {},
        hover: () => { hovered.set(term, link); },
        leave: () => { if (hovered.get(term) === link) hovered.delete(term); },
      }));
      callback(links.length ? links : undefined);
    },
  });
}

const hovered = new WeakMap<Terminal, FilePathLink>();

export function terminalPathMenu(term: Terminal | null, selection: string, cwd: string | null,
  tabId: string | undefined, report: (message: string) => void) {
  const link = selection.trim() ? parseFilePathLink(selection, cwd) : term && hovered.get(term);
  if (!link) return [];
  const zh = getLocale().startsWith("zh");
  const open = async () => {
    const path = normalizeLocalStartCwd(link.path, getAppPlatform());
    if (!path || effectiveFileType(await sftpStat("", path, "local")) !== "file") {
      throw new Error(zh ? "不是本地文件" : "Not a local file");
    }
    await openFile(path, { context: "terminal-link", mode: "taomni",
      workspaceId: tabId ? fileOpenWorkspaceForTab(tabId) : undefined, line: link.line });
  };
  return [{
    label: zh ? "使用 Taomni 打开" : "Open with Taomni",
    testId: "terminal-context-open-file",
    onClick: () => void open().catch((error) => report(String(error))),
  }];
}
