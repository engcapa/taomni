import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowLeft, ShieldAlert } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { SectionTabs, sectionTab } from "../../../crates/taomni-plugin-api/frontend/ui/SectionTabs";
import { IdentityPicker } from "./NavigationBar";
import selectStyles from "../../../crates/taomni-plugin-api/frontend/ui/themedSelect.css?inline";
import { useControl, useTranslator, type Api, type Destination } from "./control";
import { Settings, groups } from "./Settings";
import { DiagnosticNotice } from "./Policy";
import { Workbench } from "./Workbench";
import styles from "./browser.css?inline";
import chrome from "./chrome.css?inline";

type Props = {
  api: Api; active: boolean; settingsSection?: string;
  draftWindow?: import("../../../crates/taomni-plugin-api/frontend/browserDrafts").DraftChild;
};

export default function BrowserView(props: Props) {
  const [revoked, setRevoked] = useState(false);
  // A replacement API represents a new verified module activation. Do not
  // keep the previous host, inbox or identity visible while it initializes.
  const activation = useMemo(() => crypto.randomUUID(), [props.api]);
  const t = useTranslator();
  // The owning host also stops. Drop every draft, reader and pending
  // request even in a background window. Unlock never restores a page.
  useEffect(() => props.api.onBrowserRevocation?.(() => setRevoked(true)), [props.api]);
  if (!revoked) return <SessionView key={activation} {...props} />;
  return <div hidden={!props.active} className="tb-control tb-settings">
    <style>{selectStyles + styles + chrome}</style>
    <div className="tb-notice" role="status" data-testid="bv2-locked">
      {t("Vault locked. Browser pages were closed. Unlock before reopening.",
        "保险库已锁定，浏览器页面已关闭。请解锁后重新打开。")}
      <Button disabled={!props.active} data-testid="bv2-reopen" onClick={() => setRevoked(false)}>
        {t("Reopen browser", "重新打开浏览器")}
      </Button>
    </div>
  </div>;
}

function SessionView({ api, active, settingsSection, draftWindow }: Props) {
  const t = useTranslator();
  const sections = groups(t);
  const [group, setGroup] = useState(settingsSection && Object.hasOwn(sections, settingsSection)
    ? settingsSection : settingsSection ? "browser-search" : "pages");
  const { state, identity, busy, error, reload, refresh, save, choose } = useControl(api, active);
  // Opaque comparison for the current view. Never expose a launch ID or
  // the host instance itself to the DOM.
  const session = useMemo(() => state?.hostInstance ? crypto.randomUUID() : undefined, [state?.hostInstance]);
  const returnButton = useRef<HTMLButtonElement>(null);
  const enteringSettings = useRef(false);
  const pages = !settingsSection && group === "pages";
  const openSettings = (id: string) => {
    enteringSettings.current = true;
    setGroup(id);
  };
  // The shell can request the workbench while this tab is still in the
  // background. An ordinary tab switch alone must preserve the current view.
  useEffect(() => {
    if (settingsSection || draftWindow) return;
    return api.onBrowserWorkbenchRequested?.(() => {
      enteringSettings.current = false;
      setGroup("pages");
    });
  }, [api, settingsSection, draftWindow]);
  useEffect(() => {
    if (enteringSettings.current && active && !pages) {
      returnButton.current?.focus();
      enteringSettings.current = false;
    }
  }, [active, pages]);
  const retiring = state?.reason === "browser-profile-retiring";
  const quarantined = state?.reason === "browser-profile-quarantined";
  useEffect(() => {
    if (!active || !retiring || error) return;
    // Re-read full state, including engine and host. Do not replay navigation,
    // switch identity, clear an owner marker or override a failed retirement.
    let attempts = 0;
    const timer = window.setInterval(() => {
      reload();
      if (++attempts >= 20) window.clearInterval(timer);
    }, 500);
    return () => window.clearInterval(timer);
  }, [active, retiring, state?.hostInstance, error]);
  const watchingDiagnostics = !!state?.networkStatus?.diagnostics?.windows.length;
  useEffect(() => {
    if (!active || (pages && !watchingDiagnostics) || !state?.networkStatus || state.engine !== "ready") return;
    if (!pages && (enteringSettings.current || !settingsSection)) refresh();
    const interval = window.setInterval(refresh, 2500);
    return () => window.clearInterval(interval);
  }, [active, pages, group, state?.hostInstance, state?.engine, watchingDiagnostics]);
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
  const start = draftWindow?.initial;
  const initialized = useRef(false);
  const valid = !start || (state?.hostInstance === start.host &&
    state.settings.profile.identities.some((i) => i.id === start.identity && i.enabled));
  useEffect(() => {
    if (start && valid && !initialized.current) {
      initialized.current = true;
      choose(start.identity);
    }
  }, [start, valid, choose]);
  const destination = inbox[0];
  useEffect(() => {
    if (destination && active) {
      choose(destination.identityId);
      setGroup("pages");
    }
  }, [destination, active, choose]);
  const panel = state && identity && { state, identity, t, save, choose, busy, reload,
    IndependentProxyEditor: active && state.engine === "ready" ? api.IndependentProxyEditor : undefined,
    requestDiagnostics: api.requestDiagnostics,
    downloads: state.engine === "ready" ? api.downloads : undefined };
  const message = error === "browser-host-timeout" ? t("The browser host timed out. Try connecting again.",
    "浏览器进程响应超时，请重新连接。") :
    error === "browser-host-exited" ? t("The browser host stopped. Reconnect to start a new session.",
      "浏览器进程已停止，请重新连接以开启新会话。") :
    error === "browser-host-permission" ? t("The browser host could not start with the current permissions. Check module permissions.",
      "当前权限不允许启动浏览器进程，请检查模块权限。") :
    error === "browser-host-version" ? t("This browser module is incompatible with Taomni. Check for updates in the module store.",
      "此浏览器模块与 Taomni 不兼容，请到模块商店检查更新。") :
    error === "browser-host-read" ? t("Could not read the browser session. Reconnect or check the browser module in the module store.",
      "无法读取浏览器会话，请重新连接，或到模块商店检查浏览器模块。") :
    error === "browser-stale" ? t("Settings changed in another window. Reload to review them.",
    "其他窗口已修改设置。请重新读取后再操作。") :
    error === "browser-cleanup-pending" ? t("Temporary data is still locked or cannot be verified. Close diagnostics and retry.",
      "临时资料仍被占用或无法核验，请关闭诊断后重试。") :
    error === "browser-write-failed" ? t("Could not save. Check available storage.", "无法保存，请检查存储空间。") :
      t("Check the settings or reload and try again.", "请检查设置，或重新读取后重试。");
  const reconnect = pages && error.startsWith("browser-host-");
  const reloadLabel = reconnect ? t("Reconnect to browser", "重新连接浏览器") : t("Reload settings", "重新读取设置");
  return <div className={pages ? "tb-control tb-workspace" : "tb-control tb-settings"} data-testid="bv2-control"
    data-browser-session={session} data-engine={state?.engine} data-version={state?.version}
    data-closed-pages={state?.networkStatus?.retirements?.closed}
    data-retired-engines={state?.networkStatus?.retirements?.shutdown}>
    <style>{selectStyles + styles + chrome}</style>
    {pages && !panel && !error && <div className="tb-notice" role="status" aria-busy="true">
      {t("Opening browser…", "正在打开浏览器…")}
    </div>}
    {(!pages || (!panel && error)) && <header className="tb-row tb-settings-heading">
      {!settingsSection && panel &&
        <Button ref={returnButton} variant="ghost" onClick={() => setGroup("pages")} data-testid="bv2-pages">
          <ArrowLeft size={14} aria-hidden="true" />{t("Back to tabs", "返回标签页")}
        </Button>}
      <strong>{pages ? t("Tao Browser", "Tao 浏览器") : t("Browser settings", "浏览器设置")}</strong>
      {panel && <IdentityPicker {...panel} />}
      <Button data-testid="bv2-settings-reload" onClick={reload} busy={busy}>{reloadLabel}</Button>
    </header>}
    {state?.engine === "blocked" && <div className="tb-notice tb-offline" role="status" data-testid="bv2-gate">
      <ShieldAlert size={14} aria-hidden="true" />
      {retiring ? t("Finishing the previous browser session…", "正在结束上次浏览会话…") :
        quarantined ? t("Could not verify that the previous browser exited. Close browser tabs and restart Taomni to verify the profile.",
          "无法确认上次浏览进程已退出。请关闭浏览器标签并重启 Taomni，重新核验资料。") :
        pages ? t("Preview only. Web browsing is unavailable on this device.",
        "当前仅可预览网址，此设备尚未开放网页浏览。")
        : t("Browsing requires sandbox and graphics verification.", "沙箱与图形验收尚未完成，已阻止网页加载。") + " G-CEF-01"}
      {pages && (retiring || quarantined || api.openPage) && <Button data-testid="bv2-recheck-owner"
        disabled={!active} busy={busy} onClick={reload}>{t("Check again", "重新核验")}</Button>}
    </div>}
    {panel?.state.networkStatus?.repairRequired && <div className="tb-notice" role="alert">
      {t("Local policy is unreadable. The sandbox is required. Repair before connecting.",
        "本机策略无法读取。已强制启用沙箱，请修复后再连接。")}
      <Button disabled={busy} data-testid="bv2-policy-repair" onClick={() => void save({
        action: "setSandboxPrompt", value: "always", policyRevision: panel.state.networkStatus!.policyRevision,
      })}>{t("Repair local policy", "修复本机策略")}</Button>
    </div>}
    {pages && panel && active &&
      <DiagnosticNotice {...panel} settings={() => openSettings("browser-about")} />}
    {error && <div className="tb-notice" role="alert" data-testid="bv2-settings-error">{message}
      {pages && panel && <Button onClick={reload} busy={busy}>{reloadLabel}</Button>}
    </div>}
    {expired && <div className="tb-notice" role="alert">
      {t("The link expired. Try again at its source.", "链接已过期，请从原窗口重试。")}
    </div>}
    {panel && !valid && <p role="alert">
      {t("This draft belongs to a different browser session. Close the window and retry.",
        "此草稿所属的浏览器会话已更改，请关闭窗口后重试。")}
    </p>}
    {panel && valid && <fieldset disabled={busy || !active} key={panel.state.hostInstance}>
      {!pages && <SectionTabs className="tb-tabs" aria-label={t("Browser settings", "浏览器设置")}>
        {Object.entries(sections).map(([id, label]) =>
          <Button key={id} variant="ghost" {...sectionTab(id === group)} data-testid={"bv2-" + id}
            onClick={() => setGroup(id)}>{label}</Button>)}
      </SectionTabs>}
      {!settingsSection && panel.state.settings.profile.identities
        .filter((i) => i.id === panel.identity.id || i.enabled).map((item) =>
          <Workbench key={item.id} {...panel} identity={item} api={api} openSettings={openSettings} reconnect={reload}
            draftWindow={item.id === start?.identity ? draftWindow : undefined}
            activateDrafts={() => { choose(item.id); setGroup("pages"); }}
            active={active && item.id === panel.identity.id && pages}
            destination={destination?.identityId === item.id ? destination : undefined}
            consumed={(failed) => { setExpired(failed); setInbox((queue) => queue.slice(1)); }} />)}
      {active && !pages && <section>
        <Settings {...panel} group={group} key={[group, panel.identity.id, panel.state.revision].join("/")} />
      </section>}
    </fieldset>}
  </div>;
}
