import { IconButton } from "../ui/IconButton";
import { useMemo, useState } from "react";
import { ArrowLeft, ArrowRight, Home, RefreshCw } from "lucide-react";
import { useSessionStore } from "../../stores/sessionStore";
import { useAppStore } from "../../stores/appStore";
import type { SessionConfig } from "../../lib/ipc";
import { sessionTypeLabel } from "../../lib/terminalProfile";
import { useT } from "../../lib/i18n";

interface QuickConnectProps {
  onConnectInput: (value: string) => void;
  onConnectSession: (session: SessionConfig) => void;
  onHome?: () => void;
}

export function QuickConnect({ onConnectInput, onConnectSession, onHome }: QuickConnectProps) {
  const [value, setValue] = useState("");
  const [refreshing, setRefreshing] = useState(false);
  const { sessions, loadSessions } = useSessionStore();
  const setStatusMessage = useAppStore((s) => s.setStatusMessage);
  const t = useT();

  const recent = useMemo(
    () =>
      sessions
        .filter((session) => session.last_connected_at)
        .sort((a, b) => (b.last_connected_at ?? 0) - (a.last_connected_at ?? 0))
        .slice(0, 3),
    [sessions],
  );

  const submit = () => {
    const next = value.trim();
    if (!next) return;
    onConnectInput(next);
    setValue("");
  };

  const refreshSessions = async () => {
    if (refreshing) return;

    setRefreshing(true);
    setStatusMessage(t("quickConnect.refreshing"));
    try {
      await loadSessions();
      setStatusMessage(t("quickConnect.refreshed"));
    } finally {
      setRefreshing(false);
    }
  };

  return (
    <div
      data-testid="quick-connect"
      className="h-7 flex items-center gap-1 px-2 text-ui-body"
      style={{
        background: "var(--taomni-quick-bg)",
        borderBottom: "1px solid var(--taomni-divider)",
      }}
    >
      <IconButton data-testid="qc-back" className="p-0.5 hover:bg-[var(--taomni-control-hover)] rounded" label={t("quickConnect.back")} onClick={() => window.history.back()} type="button">
        <ArrowLeft className="w-3.5 h-3.5" />
      </IconButton>
      <IconButton data-testid="qc-forward" className="p-0.5 hover:bg-[var(--taomni-control-hover)] rounded" label={t("quickConnect.forward")} onClick={() => window.history.forward()} type="button">
        <ArrowRight className="w-3.5 h-3.5" />
      </IconButton>
      <IconButton data-testid="qc-home" className="p-0.5 hover:bg-[var(--taomni-control-hover)] rounded" label={t("quickConnect.homeButton")} onClick={onHome} type="button">
        <Home className="w-3.5 h-3.5" />
      </IconButton>
      <span className="taomni-divider-v h-4 mx-1" />
      <span className="text-[var(--taomni-text-muted)]">{t("quickConnect.label")}:</span>
      <input
        data-testid="qc-input"
        aria-label={t("quickConnect.label")}
        className="taomni-input flex-1 max-w-md"
        placeholder={t("quickConnect.placeholderRich")}
        value={value}
        onChange={(event) => setValue(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || event.defaultPrevented || event.nativeEvent.isComposing ||
              event.nativeEvent.keyCode === 229) return;
          // A prompt can take focus before Chromium completes this key's
          // default activation. Do not send the same Enter to its first button.
          event.preventDefault();
          if (!event.repeat) submit();
        }}
      />
      <button data-testid="qc-submit" className="taomni-btn" onClick={submit} type="button">{t("quickConnect.go")}</button>
      <span className="taomni-divider-v h-4 mx-2" />
      <span className="text-[var(--taomni-text-muted)]">{t("quickConnect.recentLabel")}</span>
      {recent.length === 0 ? (
        <span className="text-[var(--taomni-text-muted)]">{t("quickConnect.recentNone")}</span>
      ) : (
        recent.map((session) => {
          const typeLabel = sessionTypeLabel(session.session_type, session.options_json);
          return (
          <button
            data-testid="qc-recent"
            data-session-id={session.id}
            data-session-type={typeLabel}
            key={session.id}
            className="px-1.5 py-0.5 rounded hover:bg-[var(--taomni-control-hover)] underline max-w-[110px] truncate"
            style={{ color: "var(--taomni-link)" }}
            onClick={() => onConnectSession(session)}
            title={`${session.name} (${typeLabel})`}
            type="button"
          >
            {session.name}
          </button>
          );
        })
      )}
      <IconButton
        data-testid="qc-refresh"
        className="p-0.5 hover:bg-[var(--taomni-control-hover)] rounded disabled:opacity-50"
        label={refreshing ? t("quickConnect.refreshingTitle") : t("quickConnect.refreshTitle")}
        onClick={() => void refreshSessions()}
        disabled={refreshing}
        type="button"
      >
        <RefreshCw className={`w-3.5 h-3.5 ${refreshing ? "animate-spin" : ""}`} />
      </IconButton>
      {refreshing && <span className="text-[var(--taomni-text-muted)]">{t("quickConnect.refreshing")}</span>}
    </div>
  );
}
