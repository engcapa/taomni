import { useEffect, useState } from "react";
import { Globe2, Search } from "lucide-react";
import { Modal } from "../../ui/Modal";
import { useT } from "../../../lib/i18n";
import { confirmAppDialog } from "../../../lib/appDialogs";
import {
  DUCKDUCKGO_SEARCH_TEMPLATE,
  DEFAULT_SEARCH_TEMPLATE,
  GOOGLE_SEARCH_TEMPLATE,
  knownSearchEngine,
  validateSearchTemplate,
  type SearchEngineId,
} from "../../../lib/browser/url";
import type { BrowserLinkTarget, BrowserPreferences } from "../../../lib/ipc/browser";
import type { BrowserPreferencesSaveLabel } from "./browserPreferencesStore";
import { BrowserSettingsSection } from "./BrowserSettingsSection";

interface SectionCommonProps {
  preferences: BrowserPreferences;
  saving: boolean;
  save: (
    mutate: (preferences: BrowserPreferences) => BrowserPreferences,
    options?: { label?: BrowserPreferencesSaveLabel },
  ) => Promise<boolean>;
  clearError: () => void;
  error: string | null;
}

const ENGINE_OPTIONS: { id: SearchEngineId; labelKey: string; template?: string }[] = [
  { id: "bing", labelKey: "browserSettings.searchEngineBing", template: DEFAULT_SEARCH_TEMPLATE },
  { id: "google", labelKey: "browserSettings.searchEngineGoogle", template: GOOGLE_SEARCH_TEMPLATE },
  { id: "duckduckgo", labelKey: "browserSettings.searchEngineDuckDuckGo", template: DUCKDUCKGO_SEARCH_TEMPLATE },
  { id: "custom", labelKey: "browserSettings.searchEngineCustom" },
];

/** Web link opening target: built-in browser (default) or system browser. */
export function LinkTargetSection({ preferences, saving, save, changed }: SectionCommonProps & { changed: boolean }) {
  const t = useT();
  const value = preferences.linkTarget;
  const choose = (target: BrowserLinkTarget) => {
    if (saving || target === value) return;
    void save((current) => ({ ...current, linkTarget: target }), { label: "linkTarget" });
  };
  const options: { target: BrowserLinkTarget; label: string; hint: string; testId: string }[] = [
    {
      target: "internal",
      label: t("browserSettings.linkTargetInternal"),
      hint: t("browserSettings.linkInternalHint"),
      testId: "browser-link-default-internal",
    },
    {
      target: "system",
      label: t("browserSettings.linkTargetSystem"),
      hint: t("browserSettings.linkSystemHint"),
      testId: "browser-link-default-system",
    },
  ];
  return (
    <BrowserSettingsSection
      id="links"
      title={t("browserSettings.linkTargetTitle")}
      description={t("browserSettings.linkTargetHint")}
      icon={<Globe2 className="h-4 w-4" />}
      changed={changed}
    >
      <div
        role="radiogroup"
        aria-label={t("browserSettings.linkTargetTitle")}
        data-testid="browser-link-target"
        className="grid gap-2 sm:grid-cols-2"
      >
        {options.map((option) => {
          const selected = value === option.target;
          return (
            <button
              key={option.target}
              type="button"
              role="radio"
              aria-checked={selected}
              data-testid={option.testId}
              disabled={saving}
              className={`rounded border p-2 text-left focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-[var(--taomni-accent)] disabled:opacity-60 ${
                selected
                  ? "border-[var(--taomni-accent)] bg-[var(--taomni-selected)]"
                  : "border-[var(--taomni-divider)] bg-[var(--taomni-bg)] hover:bg-[var(--taomni-hover)]"
              }`}
              onClick={() => choose(option.target)}
            >
              <span className={`block text-ui-body font-semibold ${selected ? "text-[var(--taomni-accent)]" : ""}`}>
                {option.label}
              </span>
              <span className="mt-0.5 block text-ui-small text-[var(--taomni-text-muted)]">{option.hint}</span>
            </button>
          );
        })}
      </div>
    </BrowserSettingsSection>
  );
}

/** Search engine presets with a separate validated editor for custom templates. */
export function SearchEngineSection({ preferences, saving, save, clearError, error, changed }: SectionCommonProps & { changed: boolean }) {
  const t = useT();
  const [editorInitial, setEditorInitial] = useState<string | null>(null);
  const currentTemplate = preferences.searchTemplate;
  const engine = knownSearchEngine(currentTemplate);

  useEffect(() => {
    if (editorInitial === null) return;
    clearError();
    // Only reset on open; clearing on close would erase the failure message
    // while the modal is still showing it.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editorInitial]);

  const chooseEngine = (next: SearchEngineId) => {
    if (saving) return;
    if (next === "custom") {
      setEditorInitial(currentTemplate);
      return;
    }
    if (next === engine) return;
    const template = ENGINE_OPTIONS.find((option) => option.id === next)?.template;
    if (!template) return;
    void save((current) => ({ ...current, searchTemplate: template }), { label: "search" });
  };

  const closeEditor = () => setEditorInitial(null);

  return (
    <BrowserSettingsSection
      id="search"
      title={t("browserSettings.searchEngineTitle")}
      description={t("browserSettings.searchEngineHint")}
      icon={<Search className="h-4 w-4" />}
      changed={changed}
    >
      <div className="grid grid-cols-[minmax(120px,170px)_minmax(0,1fr)] items-center gap-2">
        <label htmlFor="browser-search-engine" className="text-ui-body">{t("browserSettings.searchEngineLabel")}</label>
        <select
          id="browser-search-engine"
          data-testid="browser-search-engine"
          className="taomni-input h-8 w-full max-w-sm"
          value={engine}
          disabled={saving}
          onChange={(event) => chooseEngine(event.target.value as SearchEngineId)}
        >
          {ENGINE_OPTIONS.map((option) => (
            <option key={option.id} value={option.id}>{t(option.labelKey)}</option>
          ))}
        </select>
        <span className="text-ui-small text-[var(--taomni-text-muted)]">{t("browserSettings.searchEngineTemplate")}</span>
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <code
            data-testid="browser-search-template-current"
            className="min-w-0 flex-1 truncate rounded border border-[var(--taomni-divider)] bg-[var(--taomni-bg)] px-2 py-1 font-mono text-ui-small"
            title={currentTemplate}
          >
            {currentTemplate}
          </code>
          <button
            type="button"
            data-testid="browser-search-template-edit"
            className="taomni-btn h-7 shrink-0 px-2.5 text-ui-small"
            disabled={saving}
            onClick={() => setEditorInitial(currentTemplate)}
          >
            {t("browserSettings.searchEngineEdit")}
          </button>
        </div>
      </div>
      {editorInitial !== null && (
        <SearchTemplateModal
          initial={editorInitial}
          saving={saving}
          error={error}
          onCancel={closeEditor}
          onSave={async (template) => {
            const ok = await save(
              (current) => ({ ...current, searchTemplate: template }),
              { label: "searchTemplate" },
            );
            if (ok) closeEditor();
            return ok;
          }}
        />
      )}
    </BrowserSettingsSection>
  );
}

function SearchTemplateModal({
  initial,
  saving,
  error,
  onCancel,
  onSave,
}: {
  initial: string;
  saving: boolean;
  error: string | null;
  onCancel: () => void;
  onSave: (template: string) => Promise<boolean>;
}) {
  const t = useT();
  const [draft, setDraft] = useState(initial);
  const [attempted, setAttempted] = useState(false);
  const validation = validateSearchTemplate(draft);
  const dirty = draft.trim() !== initial.trim();
  const showInlineError = !validation.ok && (attempted || draft.trim().length > 0);

  const requestClose = async () => {
    if (saving) return;
    if (!dirty) {
      onCancel();
      return;
    }
    const discard = await confirmAppDialog({
      title: t("browserSettings.searchEngineDiscardTitle"),
      message: t("browserSettings.searchEngineDiscardBody"),
      confirmLabel: t("browserSettings.searchEngineDiscard"),
      cancelLabel: t("browserSettings.proxyDirtyKeepEditing"),
      danger: true,
    });
    if (discard) onCancel();
  };

  const submit = async () => {
    setAttempted(true);
    if (saving || !validation.ok) return;
    await onSave(draft.trim());
  };

  return (
    <Modal
      title={t("browserSettings.searchEngineEditTitle")}
      testId="browser-search-template-modal"
      initialFocus='[data-testid="browser-search-template"]'
      onCancel={() => { void requestClose(); }}
      footer={(
        <>
          <button
            type="button"
            className="taomni-btn"
            data-testid="browser-search-template-cancel"
            disabled={saving}
            onClick={() => { void requestClose(); }}
          >
            {t("browserSettings.cancel")}
          </button>
          <button
            type="button"
            className="taomni-btn"
            data-primary="true"
            data-testid="browser-search-template-save"
            disabled={saving}
            onClick={() => { void submit(); }}
          >
            {saving ? t("browserSettings.saving") : t("browserSettings.searchEngineSave")}
          </button>
        </>
      )}
    >
      <p className="mb-2 text-ui-small text-[var(--taomni-text-muted)]">{t("browserSettings.searchEngineTemplateHint")}</p>
      <label htmlFor="browser-search-template-input" className="mb-1 block text-ui-small font-medium">
        {t("browserSettings.searchEngineTemplate")}
      </label>
      <input
        id="browser-search-template-input"
        data-testid="browser-search-template"
        className="taomni-input h-8 w-full font-mono"
        value={draft}
        placeholder={t("browserSettings.searchEngineTemplatePlaceholder")}
        disabled={saving}
        aria-invalid={showInlineError || undefined}
        onChange={(event) => setDraft(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.nativeEvent.isComposing) {
            event.preventDefault();
            void submit();
          }
        }}
      />
      {showInlineError && (
        <p role="alert" data-testid="browser-search-template-error" className="mt-1 text-ui-small text-ui-danger">
          {t("browserSettings.searchEngineInvalid")}
        </p>
      )}
      {error && (
        <p role="alert" data-testid="browser-search-template-save-error" className="mt-2 text-ui-small text-ui-danger">
          {error}
        </p>
      )}
    </Modal>
  );
}
