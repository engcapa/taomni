import { useEffect, useId, useRef, useState } from "react";
import { Modal } from "../ui/Modal";
import { ModalSurface } from "../ui/ModalSurface";
import { Button } from "../ui/Button";
import { MergeView } from "@codemirror/merge";
import { EditorState } from "@codemirror/state";
import { EditorView, lineNumbers } from "@codemirror/view";
import { useDocumentStore, type ViewerCloseRequest } from "../../stores/documentStore";
import { useNotepadStore } from "../../stores/notepadStore";
import { setNotepadPreferences } from "../../stores/notepadPreferences";
import { useRecentFilesStore } from "../../stores/app/recentFiles";
import { viewerTabHost } from "../../lib/notepad/host/viewerTabHost";
import { viewerSaveAs } from "../../lib/notepad/ipc";
import { getCoreNotepadBackupManager } from "../../lib/notepad/persistence/backupQueue";
import { discardViewerChanges, keepViewerDrafts, saveViewerChanges } from "../../lib/openFile/closeGuard";
import { documentPathKey, isUntitledKey } from "../../lib/openFile/pathIdentity";
import { parentPath } from "../../lib/sftp";
import { resolveNotepadSaveAsDefaults } from "../notepad/actions/saveDefaults";
import { NotepadSaveAsDialog, type NotepadSaveAsModal } from "../notepad/dialogs/FileLifecycleDialogs";
import { useViewerLabels } from "./viewerLabels";
import "./viewer.css";

interface UntitledSaveAsPrompt {
  path: string;
  modal: NotepadSaveAsModal;
  resolve: (saved: boolean) => void;
}

export function ViewerCloseDialog() {
  const request = useDocumentStore((state) => state.closeRequest);
  return request ? <CloseDecision request={request} /> : null;
}

function CloseDecision({ request }: { request: ViewerCloseRequest }) {
  const label = useViewerLabels();
  const moduleDocs = useDocumentStore((state) => state.moduleDrafts);
  const notepadDocs = useNotepadStore((state) => state.docs);
  const moduleDrafts = request.paths.map((path) => moduleDocs[documentPathKey(path)]).filter(Boolean);
  const hasUntitled = request.paths.some((path) => isUntitledKey(path));
  const savesCopy = moduleDrafts.some((draft) => draft.saveMode !== "original");
  const [pending, setPending] = useState<"draft" | "save" | "discard" | null>(null);
  const [saveAsPrompt, setSaveAsPrompt] = useState<UntitledSaveAsPrompt | null>(null);
  const saveAsSettled = useRef(false);
  const running = useRef(false);
  const [error, setError] = useState<string | null>(null);
  const displayPath = (path: string) => {
    if (!isUntitledKey(path)) return path;
    return notepadDocs[documentPathKey(path)]?.titleHint || label("未命名草稿", "Untitled");
  };
  const promptSaveAsUntitled = async (untitledPath: string): Promise<boolean> => {
    const titleHint = useNotepadStore.getState().docs[documentPathKey(untitledPath)]?.titleHint || "";
    const defaults = await resolveNotepadSaveAsDefaults(untitledPath, titleHint);
    return new Promise<boolean>((resolve) => {
      saveAsSettled.current = false;
      setSaveAsPrompt({ path: untitledPath, modal: { kind: "saveAs", ...defaults }, resolve });
    });
  };
  const cancel = () => {
    if (running.current) return;
    useDocumentStore.setState({ closeRequest: undefined });
    request.cancel?.();
  };
  const finish = () => {
    if (useDocumentStore.getState().closeRequest !== request) return;
    useDocumentStore.setState({ closeRequest: undefined });
    request.proceed();
  };
  async function persist(action: "draft" | "save" | "discard") {
    if (running.current) return;
    running.current = true;
    setPending(action);
    setError(null);
    const initial = useDocumentStore.getState();
    const changed = (path: string, completed = false) => {
      const current = useDocumentStore.getState();
      if (current.closeRequest !== request) return true;
      const key = documentPathKey(path);
      const draft = current.moduleDrafts[key];
      if (draft || initial.moduleDrafts[key]) {
        return draft !== initial.moduleDrafts[key] && (!completed || !!draft);
      }
      const doc = current.documents[key];
      if (completed && action !== "draft") return !!doc?.dirty;
      return doc?.revision !== initial.documents[key]?.revision;
    };
    const retry = () => setError(label(
      "文档已更改，请检查后重试。",
      "The document changed. Review the changes and try again.",
    ));
    try {
      if (action === "draft") {
        if (!(await keepViewerDrafts(request.paths))) return;
      } else if (action === "discard") {
        for (const path of request.paths) {
          if (changed(path)) return retry();
          const discarded = discardViewerChanges(path);
          if (discarded) await discarded;
        }
      } else {
        for (const path of request.paths) {
          if (changed(path)) return retry();
          if (isUntitledKey(path)) {
            if (!(await promptSaveAsUntitled(path))) return;
          } else if (!(await saveViewerChanges(path, request))) {
            return;
          }
        }
      }
      if (request.paths.some((path) => changed(path, true))) return retry();
      finish();
    } catch (failure) {
      const detail = String(failure);
      setError(action === "draft" ? label(
        `草稿保存失败：${detail}。文件未关闭，请重试，或取消后手动保存文件。`,
        `Draft could not be saved: ${detail}. The file remains open. Retry, or cancel and save the file manually.`,
      ) : detail);
    } finally {
      running.current = false;
      setPending(null);
    }
  }
  useEffect(() => setError(null), [request]);
  if (saveAsPrompt) {
    const prompt = saveAsPrompt;
    return <NotepadSaveAsDialog
      modal={prompt.modal}
      onClose={() => {
        setSaveAsPrompt(null);
        if (!saveAsSettled.current) {
          saveAsSettled.current = true;
          prompt.resolve(false);
        }
      }}
      onSaveAs={async (targetPath, overwrite) => {
        const oldKey = documentPathKey(prompt.path);
        const doc = useDocumentStore.getState().documents[oldKey];
        if (!doc) throw new Error(label("文档已关闭。", "The document is no longer open."));
        const res = await viewerSaveAs({
          path: targetPath,
          content: doc.content,
          encoding: doc.encoding,
          bom: doc.bom,
          eol: doc.eol,
          overwrite,
        });
        setNotepadPreferences({ lastSaveDir: parentPath(res.path) });
        useDocumentStore.getState().rekey(doc.path, res.path, {
          hash: res.hash,
          size: res.size,
          mtime: res.mtime,
        }, { encoding: doc.encoding, bom: doc.bom, eol: doc.eol, content: doc.content, skipBackupSync: true });
        viewerTabHost.rekeyDoc(oldKey, res.path);
        await getCoreNotepadBackupManager().pruneDoc(oldKey).catch(() => undefined);
        useRecentFilesStore.getState().recordRecent(res.path);
        saveAsSettled.current = true;
        prompt.resolve(true);
      }}
    />;
  }
  const external = request.paths.some((path) => useDocumentStore.getState().documents[documentPathKey(path)]?.external);
  return <Modal title={label("保存未保存的更改？", "Save unsaved changes?")} testId="viewer-close-dialog"
    initialFocus='[data-testid="viewer-close-cancel"]' returnFocus={request.returnFocus} onCancel={cancel}
    footer={<>
      <Button variant="danger" data-testid="viewer-close-discard" disabled={!!pending} busy={pending === "discard"}
        onClick={() => void persist("discard")}>{label("放弃更改", "Discard changes")}</Button>
      {moduleDrafts.every((draft) => !!draft.keep) && <Button data-testid="viewer-close-keep-draft" disabled={!!pending} busy={pending === "draft"}
        onClick={() => void persist("draft")}>{label("保留草稿", "Keep draft")}</Button>}
      <Button data-testid="viewer-close-cancel" disabled={!!pending} onClick={cancel}>{label("取消", "Cancel")}</Button>
      <Button variant="primary" data-testid="viewer-close-save" disabled={!!pending} busy={pending === "save"}
        onClick={() => void persist("save")}>{savesCopy || hasUntitled ? label("保存更改…", "Save changes…") : label("保存", "Save")}</Button>
    </>}>
    <p>{request.paths.map((path) => <span className="block" key={path}>{displayPath(path)}</span>)}</p>
    {external && <p>{label("磁盘版本已更改。取消关闭后可在文件横幅比较差异、重新加载或保留我的版本。",
      "The disk version changed. Cancel closing to compare, reload or keep your version in the file banner.")}</p>}
    {error && <p className="text-ui-danger" role="alert" data-testid="viewer-close-error">{error}</p>}
  </Modal>;
}

export function ViewerDiff({ disk, mine, onClose }: { disk: string; mine: string; onClose: () => void }) {
  const label = useViewerLabels();
  const host = useRef<HTMLDivElement>(null);
  const titleId = useId();
  useEffect(() => {
    if (!host.current) return;
    const extensions = [lineNumbers(), EditorState.readOnly.of(true), EditorView.editable.of(false), EditorView.theme({ "&": { height: "100%", color: "var(--text)", background: "var(--bg)" }, ".cm-scroller": { overflow: "auto", fontSize: "var(--taomni-fs-body)" } })];
    const view = new MergeView({ parent: host.current, a: { doc: disk, extensions }, b: { doc: mine, extensions }, highlightChanges: true, gutter: true });
    return () => view.destroy();
  }, [disk, mine]);
  return <ModalSurface className="taomni-modal fv-diff-dialog" data-testid="viewer-diff" aria-labelledby={titleId}
    initialFocus="footer button" onCancel={onClose}>
    <h2 id={titleId}>{label("磁盘版本 ← → 我的版本", "Disk version ← → My version")}</h2>
    <div ref={host} className="fv-diff" />
    <footer className="taomni-modal-footer"><Button onClick={onClose}>{label("关闭", "Close")}</Button></footer>
  </ModalSurface>;
}
