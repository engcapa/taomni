import { useCallback, useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  browserModuleGrants,
  type ModuleAccessRow,
  type IdentityDirectorySnapshot,
} from "../../lib/ipc/browserIdentity";
import { Button } from "../ui/Button";

/** Only the ordinary local shell can inspect/revoke grants. No subject paths,
 * credential references or sites are needed to explain a module's authority. */
export function BrowserModulePermissions({ directory }: { directory: IdentityDirectorySnapshot }) {
  const t = useT(),
    [open, setOpen] = useState(false),
    [rows, setRows] = useState<ModuleAccessRow[]>([]),
    [busy, setBusy] = useState(false),
    [failed, setFailed] = useState(false);
  const seq = useRef(0);
  const load = useCallback(async (key?: ModuleAccessRow["grant"]["key"]) => {
    const version = ++seq.current;
    setBusy(true);
    setFailed(false);
    try {
      const next = await browserModuleGrants(key);
      if (seq.current === version) setRows(next);
    } catch {
      if (seq.current === version) setFailed(true);
    } finally {
      if (seq.current === version) setBusy(false);
    }
  }, []);
  useEffect(() => {
    if (open) {
      setRows([]);
      void load();
    }
    return () => {
      ++seq.current;
    };
  }, [directory.revision, open, load]);
  return (
    <section aria-label={t("browser.modulePermissions")}>
      <Button data-testid="browser-module-permissions" aria-expanded={open} onClick={() => setOpen(!open)}>
        {t("browser.modulePermissions")}
      </Button>
      {open && (
        <div data-testid="browser-module-grant-list" aria-busy={busy}>
          {failed ? (
            <p role="alert">
              {t("browser.identityFailed")}{" "}
              <Button onClick={() => void load()}>{t("browser.panelRetry")}</Button>
            </p>
          ) : !busy && !rows.length ? (
            <p>{t("browser.moduleNoGrants")}</p>
          ) : null}
          {rows.map(({ grant, scope }) => (
            <div key={JSON.stringify([grant.key, scope])} data-testid="browser-module-grant-row">
              <span>
                {grant.key.module === "taomni-plugin-mail" ? "Mail" : grant.key.module} ·{" "}
                {grant.key.capability === "mail.attachment-preview"
                  ? t("browser.moduleAttachment")
                  : grant.key.capability}{" "}
                ·{" "}
                {directory.identities.find((i) => i.id === grant.key.identity)?.name ??
                  t("browser.identityUnavailable")}{" "}
                · {t(scope === "session" ? "browser.moduleSession" : "browser.modulePersistent")}
              </span>
              <Button
                data-testid="browser-module-grant-revoke"
                disabled={busy}
                onClick={() => void load(grant.key)}
              >
                {t("browser.moduleRevoke")}
              </Button>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
