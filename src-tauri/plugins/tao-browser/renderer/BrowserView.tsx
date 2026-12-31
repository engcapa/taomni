import { useEffect, useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { SectionTabs, sectionTab } from "../../../crates/taomni-plugin-api/frontend/ui/SectionTabs";
import { ThemedSelect } from "../../../crates/taomni-plugin-api/frontend/ui/ThemedSelect";
import selectStyles from "../../../crates/taomni-plugin-api/frontend/ui/themedSelect.css?inline";
import { useControl, useTranslator, type Api, type Destination } from "./control";
import { Settings, groups } from "./Settings";
import { Workbench } from "./Workbench";
import styles from "./browser.css?inline";

export default function BrowserView({ api, active, settingsSection }: {
  api: Api; active: boolean; settingsSection?: string;
}) {
  const t = useTranslator();
  const sections = groups(t);
  const [group, setGroup] = useState(settingsSection && Object.hasOwn(sections, settingsSection)
    ? settingsSection : settingsSection ? "browser-search" : "pages");
  const { state, identity, busy, error, reload, save, choose } = useControl(api, active);
  const [inbox, setInbox] = useState<Destination[]>([]);
  const [expired, setExpired] = useState(false);
  useEffect(() => {
    if (settingsSection || !active || !state || busy) return;
    return api.receiveBrowserLinks?.((value) => {
      if (value.revision !== state.revision || !state.settings.profile.identities.some(
        (i) => i.id === value.identityId && i.enabled)) {
        setExpired(true);
        return;
      }
      setInbox((queue) => [...queue, value]);
    });
  }, [api, state, busy, active, settingsSection]);
  const destination = inbox[0];
  useEffect(() => {
    if (destination && active) {
      choose(destination.identityId);
      setGroup("pages");
    }
  }, [destination, active, choose]);
  const panel = state && identity && { state, identity, t, save, choose, busy,
    downloads: state.engine === "ready" ? api.downloads : undefined };
  const message = error === "browser-stale" ? t("Settings changed in another window. Reload to review them.",
    "其他窗口已修改设置。请重新读取后再操作。") :
    error === "browser-write-failed" ? t("Could not save. Check available storage.", "无法保存，请检查存储空间。") :
      t("Check the settings or reload and try again.", "请检查设置，或重新读取后重试。");
  return <div className="tb-control" data-testid="bv2-control">
    <style>{selectStyles + styles}</style>
    <header className="tb-row">
      <strong>Tao Browser</strong>
      {panel && <ThemedSelect label={t("Identity", "身份")} testId="bv2-identity" disabled={busy}
        options={panel.state.settings.profile.identities.map((i) => ({
          value: i.id, label: i.name + (i.enabled ? "" : t(" (disabled)", "（已停用）")),
        }))} value={panel.identity.id} onChange={choose} />}
      <Button onClick={reload} busy={busy}>{t("Reload settings", "重新读取设置")}</Button>
    </header>
    {state?.engine !== "ready" && <p role="status" data-testid="bv2-gate">{t("Browsing blocked pending sandbox and graphics verification.",
      "沙箱与图形验收尚未通过，已阻止网页加载。")} G-CEF-01</p>}
    {error && <p role="alert">{message}</p>}
    {expired && <p role="alert">{t("The link expired. Try again at its source.", "链接已过期，请从原窗口重试。")}</p>}
    {panel && <fieldset disabled={busy || !active} key={panel.state.hostInstance}>
      <SectionTabs className="tb-tabs" aria-label={t("Browser", "浏览器")}>
        {Object.entries(settingsSection ? sections : { pages: t("Pages", "网页"), ...sections }).map(([id, label]) =>
          <Button key={id} {...sectionTab(id === group)} data-testid={"bv2-" + id}
            onClick={() => setGroup(id)}>{label}</Button>)}
      </SectionTabs>
      {!settingsSection && <div hidden={group !== "pages"}>
        {panel.state.settings.profile.identities.filter((i) => i.id === panel.identity.id || i.enabled).map((item) =>
          <div hidden={item.id !== panel.identity.id} key={item.id}>
            <Workbench {...panel} identity={item} api={api} active={active && item.id === panel.identity.id && group === "pages"}
              destination={destination?.identityId === item.id ? destination : undefined}
              consumed={(failed) => { setExpired(failed); setInbox((queue) => queue.slice(1)); }} />
          </div>)}
      </div>}
      {active && group !== "pages" && <section>
        <Settings {...panel} group={group} key={[group, panel.identity.id, panel.state.revision].join("/")} />
      </section>}
    </fieldset>}
  </div>;
}
