import { useEffect, useState } from "react";
import { listSessions, type SessionConfig } from "../../lib/ipc";
import { useT } from "../../lib/i18n";

interface AcpProxyPatch {
  proxy_mode?: string;
  proxy_session_id?: string | null;
  proxy_url?: string | null;
}

interface Props {
  mode?: string | null;
  sessionId?: string | null;
  proxyUrl?: string | null;
  includeInherit?: boolean;
  includeSession?: boolean;
  testIdPrefix: string;
  fieldContext?: { label: string; invalid: boolean; errorId: string };
  onChange: (patch: AcpProxyPatch) => void;
}

interface ProxySessionOption {
  id: string;
  name: string;
  host: string;
  port: number;
}

function normalizedMode(mode: string | null | undefined, includeInherit: boolean): string {
  if (mode === "direct" || mode === "app" || mode === "session" || mode === "manual") return mode;
  return includeInherit ? "inherit" : "direct";
}

export function AcpProxyFields({
  mode,
  sessionId,
  proxyUrl,
  includeInherit = false,
  includeSession = true,
  testIdPrefix,
  fieldContext,
  onChange,
}: Props) {
  const t = useT();
  const [proxySessions, setProxySessions] = useState<ProxySessionOption[]>([]);
  const selectedMode = normalizedMode(mode, includeInherit);

  useEffect(() => {
    if (!includeSession) return;
    listSessions()
      .then((sessions: SessionConfig[]) => {
        setProxySessions(
          sessions
            .filter((session) => session.session_type === "Proxy")
            .map((session) => ({
              id: session.id,
              name: session.name,
              host: session.host,
              port: session.port,
            })),
        );
      })
      .catch(() => setProxySessions([]));
  }, [includeSession]);

  const modes = [
    ...(includeInherit ? [{ value: "inherit", label: t("aiSettings.acpProxyInherit") }] : []),
    { value: "direct", label: t("aiSettings.acpProxyDirect") },
    { value: "app", label: t("aiSettings.acpProxyApp") },
    ...(includeSession ? [{ value: "session", label: t("settings.appProxyModeSession") }] : []),
    { value: "manual", label: t("settings.appProxyModeManual") },
  ];

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap gap-x-3 gap-y-1.5" role={includeSession ? undefined : "radiogroup"}
        aria-label={includeSession ? undefined : fieldContext?.label ?? t("aiSettings.codexProxyTitle")}>
        {modes.map(({ value, label }) => (
          <label key={value} className="flex items-center gap-1.5 cursor-pointer text-ui-small">
            <input
              type="radio"
              name={includeSession ? undefined : testIdPrefix}
              className={includeSession ? "accent-[var(--taomni-accent)]" : "taomni-radio"}
              checked={selectedMode === value}
              onChange={() => onChange({ proxy_mode: value })}
              data-testid={`${testIdPrefix}-${value}`}
            />
            <span>{label}</span>
          </label>
        ))}
      </div>

      {includeSession && selectedMode === "session" &&
        (proxySessions.length > 0 ? (
          <select
            className="taomni-input h-7 w-full text-ui-body"
            value={sessionId ?? ""}
            onChange={(event) => onChange({ proxy_session_id: event.target.value || null })}
            data-testid={`${testIdPrefix}-session-select`}
          >
            <option value="">{t("settings.appProxySessionPlaceholder")}</option>
            {proxySessions.map((session) => (
              <option key={session.id} value={session.id}>
                {session.name} ({session.host}:{session.port})
              </option>
            ))}
          </select>
        ) : (
          <div className="text-ui-small text-[var(--taomni-text-muted)]">
            {t("settings.appProxySessionNone")}
          </div>
        ))}

      {selectedMode === "manual" && (
        <input
          type="text"
          className="taomni-input h-7 w-full text-ui-body font-mono"
          placeholder="http://127.0.0.1:31028"
          aria-label={t("settings.appProxyModeManual")}
          aria-invalid={fieldContext?.invalid}
          aria-describedby={fieldContext?.invalid ? fieldContext.errorId : undefined}
          autoComplete={fieldContext ? "off" : undefined}
          spellCheck={fieldContext ? false : undefined}
          defaultValue={proxyUrl ?? ""}
          onChange={includeSession ? undefined : (event) => onChange({ proxy_url: event.target.value })}
          onBlur={includeSession ? (event) => onChange({ proxy_url: event.target.value.trim() || null }) : undefined}
          data-testid={`${testIdPrefix}-manual-url`}
        />
      )}
    </div>
  );
}
