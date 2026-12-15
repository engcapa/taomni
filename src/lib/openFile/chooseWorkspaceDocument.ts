import { documentWorkspaceName, type DocumentWorkspace } from "../documentWorkspaces";
import { selectOnePath } from "../ipc/files";
import { openFile } from "./index";
import { officialDocumentFormats } from "./documentFormats";
import { documentProvider } from "./documentProvider";
import { isProjectXml } from "./projectXml";

type OfficeWorkspace = Exclude<DocumentWorkspace, "notepad">;

const pending = new WeakSet<Document>();

export async function chooseWorkspaceDocument(
  workspace: OfficeWorkspace,
  trigger: HTMLElement,
  current: () => boolean,
  label: (zh: string, en: string) => string,
  workspaceId?: string,
  host?: "explorer",
): Promise<void> {
  const document = trigger.ownerDocument;
  if (!current() || pending.has(document)) return;
  pending.add(document);
  try {
    const extensions = Array.from(officialDocumentFormats)
      .filter(([, provider]) => provider.slug === workspace)
      .map(([extension]) => extension);
    if (workspace === "taoffice-project") extensions.push("xml");
    const path = await selectOnePath({
      title: label("打开文件", "Open file"),
      filters: extensions.length ? [{ name: documentWorkspaceName(workspace), extensions }] : undefined,
    });
    if (!path || !current()) return;
    const projectXml = workspace === "taoffice-project" && await isProjectXml(path);
    if (!current()) return;
    if (documentProvider(path, projectXml, workspace === "taoffice-image")?.slug !== workspace) {
      throw new Error(label("此工作区不支持所选文件。", "This workspace does not support the selected file."));
    }
    await openFile(path, { context: workspaceId ? "workspace-file" : "document-workspace", workspaceId, host, stillCurrent: current, mode: "taoffice" });
  } finally {
    pending.delete(document);
    document.defaultView?.requestAnimationFrame(() => {
      if (current() && trigger.isConnected && document.activeElement === document.body) trigger.focus();
    });
  }
}
