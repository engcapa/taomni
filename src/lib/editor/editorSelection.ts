import type { Extension } from "@codemirror/state";
import { drawSelection, EditorView } from "@codemirror/view";

// CodeMirror hides the browser caret and restarts its cursor layer animation
// on movement. Keep that behavior for all ranges, including secondary carets.
function selectionWithCaret(color: string): Extension {
  return [
    drawSelection({ cursorBlinkRate: 1000 }),
    EditorView.theme({
      ".cm-cursor, .cm-dropCursor": {
        borderLeftColor: color,
        borderLeftWidth: "2px",
        marginLeft: "-1px",
      },
      "@media (prefers-reduced-motion: reduce)": {
        ".cm-cursorLayer": {
          animationName: "none !important",
        },
      },
    }),
  ];
}

export const editorSelection = selectionWithCaret("var(--taomni-editor-caret)");
export const codeEditorSelection = selectionWithCaret("var(--taomni-code-caret)");
