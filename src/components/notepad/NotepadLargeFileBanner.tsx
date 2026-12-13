import { ChevronLeft, ChevronRight, Lock } from "lucide-react";
import { VIEWER_TEXT_HARD_LIMIT, type ViewerDocument } from "../../lib/viewer";
import { useDocumentStore } from "../../stores/documentStore";
import { useNotepadStore } from "../../stores/notepadStore";
import { useViewerLabels } from "../viewer/viewerLabels";

/** Read-only chunk preview banner for large text files (extracted from NotepadEditor). */
export function NotepadLargeFileBanner({
  document,
  docKey,
  onError,
}: {
  document: ViewerDocument;
  docKey: string;
  onError: (message: string | null) => void;
}) {
  const label = useViewerLabels();
  const sizeMb = (document.size / 1024 / 1024).toFixed(1);
  return (
    <div className="fv-banner info" data-testid="viewer-large-file">
      <Lock size={14} />
      <span>
        {document.size <= VIEWER_TEXT_HARD_LIMIT
          ? label(`大文件只读分段预览（${sizeMb} MB）`, `Large file read-only chunk preview (${sizeMb} MB)`)
          : label(
            `超大文件仅支持只读分段预览（${sizeMb} MB，超过 20 MB 编辑上限）`,
            `Oversized file read-only preview (${sizeMb} MB, exceeds 20 MB edit limit)`,
          )}
      </span>
      <span className="fv-spacer" />
      {document.size <= VIEWER_TEXT_HARD_LIMIT && (
        <button
          type="button"
          className="fv-button outline"
          data-testid="notepad-large-force-edit"
          onClick={async () => {
            try {
              await useDocumentStore.getState().open(document.path, undefined, true);
              useNotepadStore.getState().patchDoc(docKey, { largeEditConfirmed: true });
            } catch (err) {
              onError(err instanceof Error ? err.message : String(err));
            }
          }}
        >
          {label("加载全文并编辑", "Open Full File for Editing")}
        </button>
      )}
      <button
        type="button"
        className="fv-button outline"
        data-testid="viewer-chunk-prev"
        disabled={document.chunkOffset <= 0}
        onClick={() => void useDocumentStore.getState().readChunk(document.path, Math.max(0, document.chunkOffset - 256 * 1024))}
      >
        <ChevronLeft size={13} />
        {label("上一段", "Prev")}
      </button>
      <button
        type="button"
        className="fv-button outline"
        data-testid="viewer-chunk-next"
        disabled={document.eof}
        onClick={() => void useDocumentStore.getState().readChunk(document.path, document.nextOffset)}
      >
        {label("下一段", "Next")}
        <ChevronRight size={13} />
      </button>
    </div>
  );
}
