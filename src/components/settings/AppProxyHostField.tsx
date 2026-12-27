import { useId, useRef, useState } from "react";
import { useT } from "../../lib/i18n";

type Props = {
  host: string;
  testId?: string;
  embedded: boolean;
  persist: (host: string) => Promise<boolean>;
};

/** Minimal form grammar. Core still authoritatively validates/binds the route.
 * An empty host is explicitly incomplete; the editor never selects direct. */
function hostInput(raw: string): string | null {
  const value = raw.trim();
  if (!value) return "";
  if (value.length > 253 || /[\s@/?#\\%]/.test(value)) return null;
  // URL normalizes and drops a default port. Reject every explicit port first,
  // but accept a complete bracketed IPv6 literal that Core can validate.
  if (value.startsWith("[") ? !value.endsWith("]") : value.includes(":")) return null;
  try {
    const parsed = new URL(`http://${value}`);
    return parsed.hostname && !parsed.port && !parsed.username && !parsed.password ? value : null;
  } catch { return null; }
}

export function AppProxyHostField({ host, testId, embedded, persist }: Props) {
  const t = useT();
  const errorId = useId();
  const [draft, setDraft] = useState<string | null>(null);
  const [reverted, setReverted] = useState(false);
  const current = useRef<string | null>(null);
  const common = {
    type: "text", "data-testid": testId,
    "aria-label": t("settings.appProxyHost"), placeholder: t("settings.appProxyHost"),
  };
  if (embedded) return <input {...common} className="taomni-input h-7 flex-1 text-ui-body"
    value={host} onChange={event => void persist(event.currentTarget.value)} />;

  function commit(raw: string) {
    const value = hostInput(raw);
    current.current = null;
    setDraft(null);
    setReverted(value === null);
    if (value !== null && value !== host) void persist(value);
  }
  const invalid = draft !== null && hostInput(draft) === null;
  return <div className="min-w-0 flex-1">
    <input {...common} className="taomni-input h-7 w-full text-ui-body" value={draft ?? host}
      aria-invalid={invalid || undefined} aria-describedby={invalid || reverted ? errorId : undefined}
      onChange={event => {
        const raw = event.currentTarget.value;
        if (event.nativeEvent.type === "change") { commit(raw); return; }
        current.current = raw;
        setDraft(raw);
        setReverted(false);
      }}
      onBlur={() => { if (current.current !== null) commit(current.current); }}
      onKeyDown={event => {
        if (event.nativeEvent.isComposing || current.current === null) return;
        if (event.key === "Enter") {
          event.preventDefault(); event.stopPropagation(); commit(current.current);
        } else if (event.key === "Escape") {
          event.preventDefault(); event.stopPropagation(); current.current = null;
          setDraft(null); setReverted(false);
        }
      }}
    />
    {(invalid || reverted) && <span id={errorId} role="alert" data-testid="app-proxy-host-error"
      className="text-ui-small">{t("browserSettings.proxyHostInvalid")}</span>}
  </div>;
}
