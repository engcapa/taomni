import { documentWorkspaceName, type DocumentWorkspace } from "../documentWorkspaces";
import { localCreateEntry } from "../explorer";
import { confirmAppDialog } from "../appDialogs";
import { basename, parentPath } from "../filePaths";
import { selectNewFilePath } from "../ipc/files";
import { openFile } from "./index";
import { createOfficeDocument, officeFileTypes, type OfficeCreateExtension } from "./documentCreation";
import { officialDocumentFormats } from "./documentFormats";

type OfficeWorkspace = Exclude<DocumentWorkspace, "notepad">;
type Label = (zh: string, en: string) => string;

const pending = new WeakSet<Document>();

/** The blank format a workspace creates, or nothing when it only opens files. */
export function workspaceCreateType(workspace: OfficeWorkspace) {
  return officeFileTypes.find(({ extension }) => officialDocumentFormats.get(extension)?.slug === workspace);
}

export function newWorkspaceFileName(extension: OfficeCreateExtension, label: Label): string {
  const type = officeFileTypes.find((item) => item.extension === extension)!;
  return `${label("新建", "New")} ${label(type.zh, type.en)}.${extension}`;
}

/**
 * Creates a blank document on disk and opens it in its own workspace tab.
 * The current tab keeps its document: a new file never reuses the active editor.
 */
export async function createWorkspaceDocument(
  workspace: OfficeWorkspace,
  trigger: HTMLElement,
  current: () => boolean,
  label: Label,
  options: { workspaceId?: string; nearPath?: string } = {},
): Promise<string | undefined> {
  const type = workspaceCreateType(workspace);
  if (!type) throw new Error(label("此工作区不支持新建文件。", "This workspace cannot create files."));
  const document = trigger.ownerDocument;
  if (!current() || pending.has(document)) return;
  pending.add(document);
  try {
    const chosen = await selectNewFilePath({
      title: label("新建文件", "New file"),
      defaultName: newWorkspaceFileName(type.extension, label),
      nearPath: options.nearPath,
      filter: { name: documentWorkspaceName(workspace), extensions: [type.extension] },
    });
    if (!chosen || !current()) return;
    const name = basename(chosen).toLowerCase().endsWith(`.${type.extension}`)
      ? basename(chosen) : `${basename(chosen)}.${type.extension}`;
    const content = await createOfficeDocument(type.extension, label);
    if (!current()) return;
    // The native content writer publishes exclusively and rejects existing names.
    const path = await localCreateEntry(parentPath(chosen), name, false, content);
    while (current()) {
      try {
        await openFile(path, {
          context: options.workspaceId ? "workspace-file" : "document-workspace",
          workspaceId: options.workspaceId,
          mode: "taoffice",
          stillCurrent: current,
        });
        break;
      } catch (error) {
        if (!current() || !await confirmAppDialog({
          title: label("文件已创建，打开失败", "File created, but could not open it"),
          message: path + "\n" + (error instanceof Error ? error.message : String(error)),
          confirmLabel: label("重试打开", "Retry opening"),
          cancelLabel: label("关闭", "Close"),
          danger: false,
        })) break;
      }
    }
    return path;
  } finally {
    pending.delete(document);
    document.defaultView?.requestAnimationFrame(() => {
      if (current() && trigger.isConnected && document.activeElement === document.body) trigger.focus();
    });
  }
}
