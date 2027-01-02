import { FileCode2 } from "lucide-react";
import { useId } from "react";
import { useT } from "../../lib/i18n";
import { documentPreferenceVersion } from "../../lib/openFile/documentPolicy";
import { Button } from "../ui/Button";
import { SettingsSwitch } from "../ui/SettingsSwitch";
import { LocalDocumentAccess } from "./LocalDocumentAccess";
import { useDocumentPolicy } from "./useDocumentPolicy";

export function LocalDocumentSettings() {
  const t = useT();
  const id = useId();
  const { saved, problem, busy, draft, locked, justSaved, toggle, reset, retry } = useDocumentPolicy();
  const migration = saved?.migration;
  const warning = migration === "conflict" || migration === "invalid" || migration === "unreadable";
  return (
    <section data-testid="file-open-local-html-settings" className="mt-5 space-y-2 text-ui-body"
      aria-labelledby={id} aria-busy={!!busy}>
      <h3 id={id} className="font-semibold">{t("coreDocuments.heading")}</h3>
      <LocalDocumentAccess />
      <div className="flex flex-wrap items-center gap-2 border-t border-[var(--taomni-divider)] pt-3">
        <h4 className="font-semibold">{t("coreDocuments.compatibility")}</h4>
        {saved?.scripts && !locked && <span data-testid="local-document-modified" className="text-ui-small text-[var(--taomni-accent)]">
          {t("coreDocuments.modified")}
        </span>}
        <Button data-testid="local-document-reset" className="ml-auto" disabled={locked || !!busy || !saved?.scripts}
          onClick={() => void reset()}>{t("coreDocuments.reset")}</Button>
      </div>
      <p data-testid="local-document-offline" className="text-[var(--taomni-text-muted)]">
        {t("coreDocuments.offline")}
      </p>
      {locked && <p role="status">{t("coreDocuments.locked")}</p>}
      {saved && !locked && <>
        <SettingsSwitch data-testid="local-document-scripts" label={t("coreDocuments.scripts")} tone="warning"
          description={t("coreDocuments.scope")} icon={<FileCode2 aria-hidden="true" className="size-5" />}
          checked={saved.scripts} saving={!!busy} onToggle={toggle} />
        <p data-testid="local-document-execution" data-allowed="false" className="text-ui-small">
          {t("coreDocuments.execution")}
        </p>
        <p data-testid="local-document-migration" data-status={migration} data-stored={saved.stored}
          data-settings-revision={documentPreferenceVersion(saved)}
          className={warning ? "text-ui-small text-ui-warning" : "text-ui-small text-[var(--taomni-text-muted)]"}
          role="status">{t(`coreDocuments.migration.${migration}`)}</p>
      </>}
      {problem && !locked && <div data-testid="local-document-error" role="alert" className="flex flex-wrap items-center gap-2">
        <span className="text-ui-danger">{t(`coreDocuments.${problem}`)}</span>
        {draft !== undefined && <span data-testid="local-document-draft">
          {t(draft ? "coreDocuments.pendingOn" : "coreDocuments.pendingOff")}
        </span>}
        <Button data-testid="local-document-retry" disabled={!!busy} onClick={() => void retry()}>
          {t("coreDocuments.retry")}
        </Button>
      </div>}
      <div role="status" data-testid="local-document-status" className="text-ui-small text-[var(--taomni-text-muted)]">
        {busy ? t(`coreDocuments.${busy}`) : justSaved ? t("coreDocuments.saved") : ""}
      </div>
    </section>
  );
}
