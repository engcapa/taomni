import { useEffect, useRef, useState } from "react";
import type { EditorView } from "@codemirror/view";
import { open } from "@tauri-apps/plugin-dialog";
import { Button } from "../../ui/Button";
import { useViewerLabels } from "../viewerLabels";
import { importExtensions, importMarkdown } from "./importDocuments";

export function MarkdownImport({ view, readOnly, onError }: {
  view: () => EditorView | null; readOnly: boolean; onError: (message: string) => void;
}) {
  const label = useViewerLabels();
  const [busy, setBusy] = useState(false);
  const generation = useRef(0);
  useEffect(() => () => { generation.current++; }, []);
  const choose = async () => {
    const editor = view();
    if (!editor || editor.state.readOnly || busy) return;
    const doc = editor.state.doc;
    const range = editor.state.selection.main;
    const token = ++generation.current;
    setBusy(true);
    try {
      const paths = await open({ multiple: true, filters: [{ name: "Markdown", extensions: importExtensions }] });
      if (!paths?.length || generation.current !== token) return;
      const insert = await importMarkdown(paths);
      if (generation.current !== token) return;
      if (editor !== view() || editor.state.readOnly || editor.state.doc !== doc) {
        throw new Error(label("文档已更改，请重新选择导入位置", "Document changed. Choose the insertion point again."));
      }
      editor.dispatch({ changes: { from: range.from, to: range.to, insert }, selection: { anchor: range.from + insert.length } });
      editor.focus();
    } catch (error) {
      if (generation.current === token) onError(String(error));
    } finally {
      if (generation.current === token) setBusy(false);
    }
  };
  return <Button variant="ghost" disabled={readOnly || busy} data-testid="markdown-import" onClick={() => void choose()}>
    {busy ? label("导入中…", "Importing…") : label("导入", "Import")}
  </Button>;
}
