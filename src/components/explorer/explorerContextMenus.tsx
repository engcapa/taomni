import { openSftpMenus } from "./explorerSftpMenu";
import type { SendToSftp } from "./explorerSftp";
import { canImport, generateMarkdown } from "../viewer/markdown/importDocuments";
import { ClipboardPaste, Copy, ExternalLink, FilePlus, FolderPlus, Info, Link, Pencil, RefreshCw, Scissors, Send, Terminal, Trash2 } from "lucide-react";
import { effectiveFileType, type FileEntry } from "../../lib/sftp";
import { getAppPlatform } from "../../lib/runtime";
import type { MenuItem } from "../ContextMenu";
import type { ExplorerOperations } from "./useExplorerOperations";
import { fileOpenMenu } from "./fileOpenMenu";
import { EXPLORER_TEXT_FILE_TYPES } from "./explorerFileTypes";

type Label = (zh: string, en: string) => string;
export function explorerItemMenu(entries: FileEntry[], path: string, operations: ExplorerOperations, label: Label,
  openExplorer: (path: string, forceNew?: boolean) => void, terminal: (path: string) => void, workspaceId?: string, send?: (paths: string[]) => void, sendToOpen?: SendToSftp): MenuItem[] {
  const first = entries[0];
  const multi = entries.length !== 1;
  const directory = !multi && effectiveFileType(first) === "dir";
  const mac = getAppPlatform() === "macos";
  const mod = mac ? "⌘" : "Ctrl+";
  const paths = entries.map((entry) => entry.path);
  return [
    ...(entries.every((item) => effectiveFileType(item) === "file" && canImport(item.path)) ? [{
      label: label("导入为 Markdown", "Import as Markdown"), testId: "explorer-context-import-markdown",
      onClick: () => void generateMarkdown(entries.map((item) => item.path), path)
        .catch((error) => operations.notify(String(error), true, error)),
    }] : []),
    ...(!multi && !directory ? [{ label: label("打开方式", "Open with"), testId: "explorer-context-open-with", children: fileOpenMenu(first.path, workspaceId, label, (message, error) => operations.notify(message, true, error)) }] : []),
    { label: label("打开", "Open"), testId: "explorer-context-open", icon: <ExternalLink />, shortcut: "Enter", onClick: () => { for (const entry of entries) void operations.open(entry); } },
    ...(directory ? [{ label: label("在新的 Explorer 标签中打开", "Open in new Explorer tab"), testId: "explorer-context-newtab", icon: <ExternalLink />, onClick: () => openExplorer(first.path, true) }] : []),
    { label: label("在终端中打开", "Open in terminal"), testId: "explorer-context-terminal", icon: <Terminal />, onClick: () => terminal(directory ? first.path : path) },
    ...(send && entries.length && entries.every(({ fileType }) => fileType === "dir" || fileType === "file") ? [{
      label: label("发送到 SFTP…", "Send to SFTP…"), testId: "explorer-context-send-sftp", icon: <Send />,
      disabled: operations.busy, disabledReason: label("正在处理文件", "File operation in progress"),
      onClick: () => send(paths),
    }, ...(sendToOpen ? openSftpMenus(paths, label, sendToOpen, (error) => operations.notify(error, true), operations.busy) : [])] : []),
    { label: "", separator: true },
    { label: label("剪切", "Cut"), testId: "explorer-context-cut", icon: <Scissors />, shortcut: `${mod}X`, disabled: operations.busy, onClick: () => void operations.copy(entries, true) },
    { label: label("复制", "Copy"), testId: "explorer-context-copy", icon: <Copy />, shortcut: `${mod}C`, onClick: () => void operations.copy(entries, false) },
    { label: label("复制路径", "Copy path"), testId: "explorer-context-copy-path", icon: <Link />, onClick: () => void operations.copyPath(entries.map((entry) => entry.path)) },
    { label: "", separator: true },
    { label: label("重命名", "Rename"), testId: "explorer-context-rename", icon: <Pencil />, shortcut: "F2", disabled: multi || operations.busy, disabledReason: multi ? label("请选择单个文件", "Select a single item") : label("正在处理文件", "File operation in progress"), onClick: () => operations.setRenamePath(first.path) },
    { label: "", separator: true },
    { label: label("属性", "Properties"), testId: "explorer-context-properties", icon: <Info />, shortcut: "Alt+Enter", onClick: () => operations.setProperties(entries) },
    { label: "", separator: true },
    { label: label("删除…", "Delete…"), testId: "explorer-context-delete", icon: <Trash2 />, shortcut: mac ? "⌘⌫" : "Del", danger: true, disabled: operations.busy, onClick: () => operations.remove(entries) },
  ];
}
export function explorerEmptyMenu(path: string, operations: ExplorerOperations, label: Label, refresh: () => void): MenuItem[] {
  return [
    { label: label("新建文件夹", "New folder"), testId: "explorer-context-new-folder", icon: <FolderPlus />, disabled: operations.busy, onClick: () => void operations.create(true) },
    { label: label("新建文本文件", "New text file"), testId: "explorer-context-new-file", icon: <FilePlus />, children: EXPLORER_TEXT_FILE_TYPES.map((fileType) => ({
      label: label(fileType.zh, fileType.en), testId: fileType.extension === "txt" ? "explorer-new-file" : `explorer-new-file-${fileType.extension}`,
      disabled: operations.busy, onClick: () => void operations.create(false, fileType.extension),
    })) },
    { label: label("新建 TaOffice 文件…", "New TaOffice file…"), testId: "explorer-context-new-taoffice-file", icon: <FilePlus />, disabled: operations.busy, onClick: () => operations.startNewFile("taoffice") },
    { label: label("新建其他文件…", "New file of another type…"), testId: "explorer-context-new-typed-file", icon: <FilePlus />, disabled: operations.busy, onClick: () => operations.startNewFile() },
    { label: "", separator: true },
    { label: label("粘贴", "Paste"), testId: "explorer-context-paste", icon: <ClipboardPaste />, disabled: operations.busy, onClick: () => void operations.paste() },
    { label: "", separator: true },
    { label: label("刷新", "Refresh"), testId: "explorer-context-refresh", icon: <RefreshCw />, shortcut: "F5", onClick: refresh },
    { label: label("在系统文件管理器中显示", "Show in system file manager"), testId: "explorer-context-reveal", icon: <ExternalLink />, onClick: () => void operations.reveal(path) },
  ];
}
