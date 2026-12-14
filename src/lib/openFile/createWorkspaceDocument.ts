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

const lastNumberedName = 99;

/** The blank format a workspace creates, or nothing when it only opens files. */
export function workspaceCreateType(workspace: OfficeWorkspace) {
  return officeFileTypes.find(({ extension }) => officialDocumentFormats.get(extension)?.slug === workspace);
}

export function newWorkspaceFileName(extension: OfficeCreateExtension, label: Label): string {
  const type = officeFileTypes.find((item) => item.extension === extension)!;
  return `${label("新建", "New")} ${label(type.zh, type.en)}.${extension}`;
}

/** True when exclusive creation failed because the chosen name is already taken. */
export function isAlreadyExistsError(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error);
  return message.trimStart().startsWith("already_exists:");
}

/** The chosen name first, then `名称 (2).ext` through `名称 (99).ext`. */
export function numberedFileNames(name: string, last = lastNumberedName): string[] {
  const dot = name.lastIndexOf(".");
  const base = dot > 0 ? name.slice(0, dot) : name;
  const extension = dot > 0 ? name.slice(dot) : "";
  return Array.from({ length: last }, (_, index) =>
    index === 0 ? name : `${base} (${index + 1})${extension}`);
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
  options: { host?: "explorer"; workspaceId?: string; nearPath?: string } = {},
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
    // Exclusive creation: an existing file is never replaced. A taken name is retried
    // as "name (2).ext" through "name (99).ext" and the created path is what opens.
    const directory = parentPath(chosen);
    let path: string | undefined;
    for (const candidate of numberedFileNames(name)) {
      if (!current()) return;
      try {
        path = await localCreateEntry(directory, candidate, false, content);
        break;
      } catch (error) {
        if (!isAlreadyExistsError(error)) throw error;
      }
    }
    if (!path) throw new Error(label("同名文件过多，请换一个名称。", "Too many files with this name; choose another name."));
    while (current()) {
      try {
        await openFile(path, {
          context: options.workspaceId ? "workspace-file" : "document-workspace",
          workspaceId: options.workspaceId,
          host: options.host,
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
