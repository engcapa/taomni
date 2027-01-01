import { useId } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { Button } from "../ui/Button";
import { useWebLinkPreference } from "./useWebLinkPreference";

export function WebLinkSettings() {
  const t = useT();
  const id = useId();
  const { saved, busy, problem, retryChoice, justSaved, choose, retry, reset } = useWebLinkPreference();
  const changed = saved && saved.target !== "ask";
  const disabled = !!busy || problem === "loadError";
  const restore = () => reset(() => confirmAppDialog({
    title: t("webLinks.resetTitle"),
    message: t("webLinks.resetBody"),
    confirmLabel: t("webLinks.reset"),
    cancelLabel: t("common.cancel"),
  }));

  return (
    <section data-testid="web-links-settings" aria-labelledby={id} aria-busy={!!busy}
      className="mb-5 space-y-3 rounded-md border border-[var(--taomni-divider)] bg-[var(--taomni-panel-bg)] p-3 text-ui-body">
      <div className="flex flex-wrap items-center gap-2">
        <h3 id={id} className="text-ui-title font-semibold">{t("webLinks.heading")}</h3>
        {changed && <span data-testid="web-links-modified" className="text-ui-small text-[var(--taomni-accent)]">
          {t("webLinks.modified")}
        </span>}
        <Button data-testid="web-links-reset" className="ml-auto" disabled={!changed || disabled} onClick={() => void restore()}>
          {t("webLinks.reset")}
        </Button>
      </div>
      <p className="text-[var(--taomni-text-muted)]">{t("webLinks.scope")}</p>
      {saved && (
        <>
          <div role="radiogroup" aria-labelledby={id} data-testid="web-links-target"
            className="flex flex-wrap gap-x-5 gap-y-2">
            {(["ask", "system"] as const).map(value => (
              <label key={value} className="inline-flex items-center gap-2">
                <input type="radio" name={id} value={value} data-testid={`web-links-${value}`}
                  className="accent-[var(--taomni-accent)]"
                  checked={saved.target === value} disabled={disabled} onChange={() => void choose(value)} />
                {t(`webLinks.${value}`)}
              </label>
            ))}
            {(saved.target === "plugin" || saved.browserReady) && (
              <label className="inline-flex items-center gap-2">
                <input type="radio" name={id} value="plugin" data-testid="web-links-plugin"
                  className="accent-[var(--taomni-accent)]" checked={saved.target === "plugin"}
                  disabled={disabled || !saved.browserReady} onChange={() => void choose("plugin")} />
                {t("webLinks.plugin")}
              </label>
            )}
          </div>
          <p className="text-ui-small text-[var(--taomni-text-muted)]">{t("webLinks.systemHint")}</p>
          {saved.warning && <p role="status" data-testid="web-links-warning" className="text-ui-warning">
            {t("webLinks.readWarning")}
          </p>}
          {saved.target === "plugin" && !saved.browserReady && <div className="flex flex-wrap items-center gap-2">
            <p role="status" data-testid="web-links-unavailable">{t("webLinks.savedUnavailable")}</p>
            <Button data-testid="web-links-manage" onClick={() => openSettingsSection("module-store")}>
              {t("webLinks.manage")}
            </Button>
          </div>}
        </>
      )}
      {problem && <div role="alert" data-testid="web-links-error" className="flex flex-wrap items-center gap-2">
        <span className="text-ui-danger">{t(`webLinks.${problem}`)}</span>
        {retryChoice && <span data-testid="web-links-draft">
          {t("webLinks.pending", { target: t(`webLinks.${retryChoice}`) })}
        </span>}
        <Button data-testid="web-links-retry" disabled={!!busy} onClick={retry}>{t("webLinks.retry")}</Button>
      </div>}
      <div role="status" data-testid="web-links-status" className="text-ui-small text-[var(--taomni-text-muted)]">
        {busy ? t(`webLinks.${busy}`) : justSaved ? t("webLinks.saved") : ""}
      </div>
    </section>
  );
}
