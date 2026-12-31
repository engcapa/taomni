import { useEffect, useId, useRef, useState } from "react";
import { usePluginFrontendRegistry } from "../../lib/usePluginFrontendRegistry";
import { openPluginTab } from "../../lib/pluginTabs";
import { PluginTabPane } from "../plugins/PluginTabPane";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";

interface Props {
  requested: string | null;
  manage: () => void;
  dismiss: () => void;
}

function sectionFor(query: string) {
  const value = query.toLowerCase();
  if (/proxy|代理/.test(value)) return "browser-network";
  if (/identit|身份/.test(value)) return "browser-identities";
  if (/downloads|下载/.test(value)) return "browser-downloads";
  if (/data|数据/.test(value)) return "browser-data";
  if (/browser engine|webrtc|浏览器引擎/.test(value)) return "browser-about";
  return "browser-search";
}

/** Only the signed renderer owns browser preferences. A collapsed slot doesn't start a host. */
export function BrowserSettingsSlot({ query, notice }: { query: string; notice?: Props }) {
  const slug = "tao-browser";
  const state = usePluginFrontendRegistry(slug);
  const record = state.records[slug];
  const available = state.status === "ready" && record?.lifecycle === "enabled"
    && record.manifest?.id === "taomni-plugin-tao-browser" && Boolean(record.manifest.entry.frontend)
    && record.manifest.tabs.some((tab) => tab.kind === slug);
  const [failed, setFailed] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const t = useT();
  const target = notice?.requested ?? sectionFor(query);
  if (!available) return notice ? <BrowserModuleNotice {...notice} /> : null;
  return <section data-testid="settings-browser-module" className="my-2 min-w-0">
    {notice ? <Button variant="ghost" onClick={notice.dismiss}>{t("webLinks.dismissSettingsNotice")}</Button> :
      <Button aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>Tao Browser</Button>}
    <Button data-testid="settings-browser-open" onClick={() => {
      try { openPluginTab({ slug, kind: slug }); setFailed(false); }
      catch { setFailed(true); }
    }}>{t("plugins.open", { title: "Tao Browser" })}</Button>
    {failed && <p role="alert">{t("plugins.loadFailed")}</p>}
    {(expanded || notice) && <PluginTabPane key={target}
      tab={{ id: "settings-tao-browser", plugin: { slug, kind: slug } }} active
      componentProps={{ settingsSection: target }} className="max-h-[55vh] overflow-auto" />}
  </section>;
}

export function BrowserModuleNotice({ requested, manage, dismiss }: Props) {
  const t = useT();
  const message = useId();
  const control = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (requested) control.current?.focus({ preventScroll: true });
  }, [requested]);
  return (
    <div data-testid="settings-browser-unavailable"
      className="mt-2 flex flex-wrap items-center gap-2 rounded border border-[var(--taomni-divider)] p-2 text-ui-body">
      <p role="status" id={message} className="min-w-0 flex-1 basis-56">{t("webLinks.settingsUnavailable")}</p>
      <Button ref={control} data-testid="settings-browser-manage" aria-describedby={message} onClick={manage}>
        {t("webLinks.manage")}
      </Button>
      <Button variant="ghost" data-testid="settings-browser-dismiss" onClick={dismiss}>
        {t("webLinks.dismissSettingsNotice")}
      </Button>
    </div>
  );
}
