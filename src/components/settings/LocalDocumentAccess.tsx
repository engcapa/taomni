import { FileCode2, FolderOpen, Globe } from "lucide-react";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";
import { SettingsSwitch } from "../ui/SettingsSwitch";
import { useLocalHtmlAccess } from "./useLocalHtmlAccess";

export function LocalDocumentAccess() {
  const t = useT();
  const { saved, locked, problem, draft, busy, justSaved, toggle, offline, retry } = useLocalHtmlAccess();
  if (locked) return null;
  const access = saved?.access;
  return (
    <div data-testid="local-html-access" className="space-y-2" aria-busy={!!busy}>
      <p className="text-ui-small text-[var(--taomni-text-muted)]">{t("coreDocuments.access.scope")}</p>
      {access && <>
        <SettingsSwitch data-testid="local-html-access-network" label={t("coreDocuments.access.network")}
          description={t("coreDocuments.access.networkHint")} icon={<Globe aria-hidden="true" className="size-4" />}
          checked={access.network} saving={!!busy} onToggle={() => toggle("network")} />
        <SettingsSwitch data-testid="local-html-access-scripts" label={t("coreDocuments.access.scripts")}
          description={t("coreDocuments.access.scriptsHint")} icon={<FileCode2 aria-hidden="true" className="size-4" />}
          checked={access.scripts} saving={!!busy} onToggle={() => toggle("scripts")} />
        <SettingsSwitch data-testid="local-html-access-resources" label={t("coreDocuments.access.resources")}
          description={t("coreDocuments.access.resourcesHint")} icon={<FolderOpen aria-hidden="true" className="size-4" />}
          checked={access.resources} saving={!!busy} onToggle={() => toggle("resources")} />
        <div className="flex flex-wrap items-center gap-2">
          <Button data-testid="local-html-access-offline" disabled={!!busy || (!access.network && !access.scripts)}
            onClick={() => void offline()}>{t("coreDocuments.access.offline")}</Button>
          <p className="text-ui-small text-[var(--taomni-text-muted)]">{t("coreDocuments.access.offlineHint")}</p>
        </div>
      </>}
      {problem && <div role="alert" data-testid="local-html-access-error"
        className="flex flex-wrap items-center gap-2 select-text text-ui-danger">
        <span>{t(`coreDocuments.access.${problem}`)}</span>
        {draft && <span data-testid="local-html-access-draft">{t("coreDocuments.access.unsaved", {
          choice: t(`coreDocuments.access.${draft.field}`),
        })}</span>}
        <Button data-testid="local-html-access-retry" disabled={!!busy} onClick={() => void retry()}>
          {t("coreDocuments.retry")}
        </Button>
      </div>}
      <p role="status" data-testid="local-html-access-status" className="text-ui-small text-[var(--taomni-text-muted)]">
        {busy ? t(`coreDocuments.${busy}`) : justSaved ? t("coreDocuments.access.saved") : ""}
      </p>
    </div>
  );
}
