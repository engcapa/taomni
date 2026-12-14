import { useMemo } from "react";
import { AlertCircle, CheckCircle2, Code2, Sparkles } from "lucide-react";
import {
  analyzeJsonSyntax,
  isJsonConfigPath,
  isJsoncPath,
  type JsonSyntaxDiagnostic,
} from "../../lib/notepad/configTools/jsonConfigTools";
import { setNotepadPreferences, useNotepadPreferences } from "../../stores/notepadPreferences";
import { useViewerLabels } from "../viewer/viewerLabels";

export interface NotepadJsonBarProps {
  path: string;
  syntaxMode?: string | null;
  content: string;
  revision: number;
  readOnly: boolean;
  onFormatJson: (revision: number) => void;
  onJumpDiagnostic: (diag: JsonSyntaxDiagnostic) => void;
  onSwitchToCode?: () => void;
  /** Visible reason when switching to Code Editor is not allowed for this document. */
  switchToCodeDisabledReason?: string;
}

/**
 * Local config-file enhancement strip for Tao Notepad (TASK-10 / DEC-02).
 * Provides revision-bound JSON syntax diagnostics, single-step undoable local
 * formatting, clean disable fallback, and explicit Code Editor handoff.
 */
export function NotepadJsonBar({
  path,
  syntaxMode,
  content,
  revision,
  readOnly,
  onFormatJson,
  onJumpDiagnostic,
  onSwitchToCode,
  switchToCodeDisabledReason,
}: NotepadJsonBarProps) {
  const label = useViewerLabels();
  // Persisted Notepad preference: reopening a file keeps the user's choice.
  const diagnosticsEnabled = useNotepadPreferences((prefs) => prefs.jsonCheck);
  const isJson = isJsonConfigPath(path, syntaxMode);
  const allowComments = isJsoncPath(path);

  const analysis = useMemo(() => {
    if (!isJson || !diagnosticsEnabled) return null;
    return analyzeJsonSyntax(content, revision, { allowComments });
  }, [isJson, diagnosticsEnabled, content, revision, allowComments]);

  if (!isJson && !onSwitchToCode) return null;

  return (
    <div
      data-testid="notepad-config-bar"
      className="flex shrink-0 items-center gap-2 border-b border-[var(--taomni-divider)] bg-[var(--taomni-code-gutter-bg)] px-2 py-1 text-ui-small text-[var(--taomni-code-muted)]"
    >
      {isJson && (
        <>
          <button
            type="button"
            className="taomni-btn"
            data-testid="notepad-json-toggle"
            aria-pressed={diagnosticsEnabled}
            onClick={() => setNotepadPreferences({ jsonCheck: !diagnosticsEnabled })}
          >
            {diagnosticsEnabled ? label("JSON 校验：开", "JSON check: On") : label("JSON 校验：关", "JSON check: Off")}
          </button>
          {analysis && analysis.valid && (
            <span
              data-testid="notepad-json-status"
              data-valid="true"
              className="inline-flex items-center gap-1 text-ui-small text-[var(--taomni-code-text)]"
            >
              <CheckCircle2 className="h-3.5 w-3.5 text-ui-success" />
              {label("JSON 语法有效", "Valid JSON")}
            </span>
          )}
          {analysis && !analysis.valid && analysis.diagnostic && (
            <button
              type="button"
              data-testid="notepad-json-diagnostic"
              data-line={analysis.diagnostic.line}
              data-column={analysis.diagnostic.column}
              className="inline-flex min-w-0 items-center gap-1 truncate text-left text-ui-small text-ui-danger hover:underline"
              onClick={() => onJumpDiagnostic(analysis.diagnostic!)}
              title={analysis.diagnostic.message}
            >
              <AlertCircle className="h-3.5 w-3.5 shrink-0" />
              <span className="truncate">
                {label(
                  `JSON 语法错误 (行 ${analysis.diagnostic.line}, 列 ${analysis.diagnostic.column}): ${analysis.diagnostic.message}`,
                  `JSON error (Ln ${analysis.diagnostic.line}, Col ${analysis.diagnostic.column}): ${analysis.diagnostic.message}`,
                )}
              </span>
            </button>
          )}
          <button
            type="button"
            className="taomni-btn"
            data-testid="notepad-json-format"
            disabled={readOnly}
            onClick={() => onFormatJson(revision)}
          >
            <Sparkles className="h-3.5 w-3.5" />
            {label("格式化 JSON", "Format JSON")}
          </button>
        </>
      )}
      <span className="flex-1" />
      {onSwitchToCode && (
        <button
          type="button"
          className="taomni-btn"
          data-testid="notepad-open-code-editor"
          disabled={Boolean(switchToCodeDisabledReason)}
          title={switchToCodeDisabledReason}
          onClick={onSwitchToCode}
        >
          <Code2 className="h-3.5 w-3.5" />
          {label("用 Code Editor 打开", "Open with Code Editor")}
        </button>
      )}
      {onSwitchToCode && switchToCodeDisabledReason && (
        <span data-testid="notepad-open-code-editor-reason" className="truncate text-ui-small">
          {switchToCodeDisabledReason}
        </span>
      )}
    </div>
  );
}
