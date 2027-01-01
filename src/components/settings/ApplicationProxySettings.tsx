import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Loader2 } from "lucide-react";
import { isApplicationEditor } from "./appProxyChange";
import { withProgress } from "./settingsProgress";
import { appProxyRevision, observeAppProxyOwner } from "../../lib/appProxyLifecycle";
import { useT } from "../../lib/i18n";
import { getAppProxyConfig, type AppProxyConfig } from "../../lib/ipc/proxy";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { CopyErrorDetails } from "../ui/Toast";
import { AppProxyPanel } from "./AppProxyPanel";

type Props = { testIdPrefix?: string };

export function ApplicationProxySettings({ testIdPrefix = "app-proxy" }: Props = {}) {
  const t = useT();
  const revision = useSyncExternalStore(observeAppProxyOwner, appProxyRevision);
  const epoch = useVaultStore(state => state.securityEpoch);
  const locked = useVaultStore(state => state.state === "locked" || state.requiresUnlock);
  const pending = useVaultStore(state => state.transitionPending);

  // Drop unsaved secrets and pending decisions before a lock IPC can finish.
  // A failed lock stays covered until the Vault is explicitly unlocked.
  if (locked || pending) {
    return <p role="status" data-testid="app-proxy-locked" className="text-ui-body text-[var(--taomni-text-muted)]">
      {t(locked ? "settings.appProxyUnlock" : "settings.appProxyChecking")}
    </p>;
  }
  return <ApplicationEditor key={revision + "-" + epoch} testIdPrefix={testIdPrefix} />;
}

function ApplicationEditor({ testIdPrefix }: Props) {
  const t = useT();
  const [view, setView] = useState<AppProxyConfig>();
  const [error, setError] = useState<"read" | "owner">();
  const [reading, setReading] = useState(true);
  const [spinner, setSpinner] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let current = true;
    void withProgress(getAppProxyConfig, () => {
      if (current) setSpinner(true);
    }).then(config => {
      if (!current) return;
      if (!isApplicationEditor(config)) {
        setError("owner");
        return;
      }
      setView(config);
      setError(undefined);
    }).catch(() => { if (current) setError("read"); })
      .finally(() => {
        if (current) {
          setSpinner(false);
          setReading(false);
        }
      });
    return () => { current = false; };
  }, [attempt]);

  useEffect(() => {
    if (!attempt || reading || document.activeElement !== document.body) return;
    panel.current?.querySelector<HTMLElement>('button:enabled')?.focus({ preventScroll: true });
  }, [attempt, error, reading, view]);

  const message = error && t(error === "owner" ? "settings.appProxyAccessDenied" : "settings.appProxyReadFailed");
  return <div ref={panel} aria-busy={reading}>
    {message ? <div role="alert" data-testid="app-proxy-unavailable"
      className="flex flex-wrap items-center gap-2 text-ui-body text-ui-danger">
      {message}
      <Button data-testid="app-proxy-retry" busy={spinner} disabled={reading} onClick={() => {
        setReading(true);
        setAttempt(count => count + 1);
      }}>{t("settings.appProxyRetry")}</Button>
      <CopyErrorDetails message={message} />
    </div> : view
      ? <AppProxyPanel value={view} testIdPrefix={testIdPrefix} testButtonTestId={testIdPrefix + "-test"}
          onEditorUnavailable={reason => {
            setView(undefined);
            setError(reason);
          }} />
      : spinner && <p role="status" className="flex items-center gap-2 text-ui-body text-[var(--taomni-text-muted)]">
        <Loader2 aria-hidden="true" size={14} className="animate-spin" />
        {t("settings.appProxyChecking")}
      </p>}
  </div>;
}
