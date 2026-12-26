import { useId, useRef, useState } from "react";
import { useT } from "../../lib/i18n";

type Props = {
  port: number;
  testId?: string;
  embedded: boolean;
  persist: (port: number) => Promise<boolean>;
};

const validPort = (raw: string): number | null => {
  if (!/^\d+$/.test(raw)) return null;
  const value = Number(raw);
  return Number.isSafeInteger(value) && value >= 1 && value <= 65535 ? value : null;
};

/** The application route is live. Intermediate digits are not destinations. */
export function AppProxyPortField({ port, testId, embedded, persist }: Props) {
  const t = useT();
  const errorId = useId();
  const [draft, setDraft] = useState<string | null>(null);
  const [reverted, setReverted] = useState(false);
  const draftRef = useRef<string | null>(null);
  const common = {
    type: "number", "data-testid": testId,
    className: "taomni-input h-7 w-24 text-ui-body",
    "aria-label": t("settings.appProxyPort"), placeholder: t("settings.appProxyPort"),
  };

  // Existing embedded editors own their own draft/Save/Cancel boundary.
  // They must still receive incomplete values synchronously for their validation.
  if (embedded) return <input {...common} value={port || ""}
    onChange={(event) => void persist(parseInt(event.currentTarget.value, 10) || 0)} />;

  function endEdit(raw: string) {
    draftRef.current = null;
    setDraft(null);
    const value = validPort(raw);
    setReverted(value === null);
    if (value !== null && value !== port) void persist(value);
  }

  const invalid = draft !== null && validPort(draft) === null;
  return <div className="w-24 shrink-0">
    <input {...common} min={1} max={65535} step={1} value={draft ?? (port || "")}
      aria-invalid={invalid || undefined} aria-describedby={invalid || reverted ? errorId : undefined}
      onChange={(event) => {
        const raw = event.currentTarget.value;
        // React normalizes both native `input` (a live keystroke) and `change`
        // (the control's committed value) into onChange. Only the latter,
        // a real blur, or Enter is authorization to apply the completed edit.
        if (event.nativeEvent.type === "change") { endEdit(raw); return; }
        draftRef.current = raw;
        setDraft(raw);
        setReverted(false);
      }}
      onBlur={() => { if (draftRef.current !== null) endEdit(draftRef.current); }}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || draftRef.current === null) return;
        if (event.key === "Escape") {
          event.preventDefault(); event.stopPropagation();
          draftRef.current = null; setDraft(null); setReverted(false);
        } else if (event.key === "Enter") {
          event.preventDefault(); event.stopPropagation();
          endEdit(draftRef.current);
        }
      }}
    />
    {(invalid || reverted) && <span id={errorId} data-testid="app-proxy-port-error" role="alert" className="text-ui-small">{t("sessionEditor.invalidPort")}</span>}
  </div>;
}
