import { useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { ConfirmDialog } from "../../../crates/taomni-plugin-api/frontend/ui/ConfirmDialog";
import { ThemedSelect } from "../../../crates/taomni-plugin-api/frontend/ui/ThemedSelect";
import { Downloads } from "./Downloads";
import type { Panel, Proxy, Selector, Startup, Translate } from "./control";

export function groups(t: Translate) {
  return {
    "browser-search": t("General", "常规"),
    "browser-identities": t("Identities", "身份"),
    "browser-network": t("Network proxy", "网络代理"),
    "browser-data": t("Privacy & permissions", "隐私与权限"),
    "browser-downloads": t("Downloads", "下载"),
    "browser-about": t("About", "关于"),
  };
}

function General({ identity, save, t }: Panel) {
  const [template, setTemplate] = useState(identity.preferences.search);
  return <>
    <label>{t("HTTPS search template", "HTTPS 搜索模板")}
      <input value={template} onChange={(e) => setTemplate(e.target.value)} data-testid="bv2-search-template" />
    </label>
    <p>{t("Use {query} once in the path or query string.", "在路径或查询字符串中使用一次 {query}。")}</p>
    <Button onClick={() => void save({ action: "search", template })} disabled={template === identity.preferences.search}>
      {t("Save search", "保存搜索设置")}
    </Button>
  </>;
}

function Rules({ state, t, save }: Panel) {
  const [kind, setKind] = useState<Selector["kind"]>("exactHost");
  const [value, setValue] = useState("");
  const profile = state.settings.profile;
  const selector: Selector = kind === "exactHost" ? { kind, authority: value } :
    kind === "module" ? { kind, moduleId: value } : { kind, suffix: value };
  return <>
    <h3>{t("Open links with this identity", "通过此身份打开链接")}</h3>
    <div className="tb-row">
      <ThemedSelect label={t("Match by", "匹配方式")} value={kind} onChange={setKind} options={[
        { value: "exactHost", label: t("Exact host", "精确主机") },
        { value: "subdomain", label: t("Subdomains", "子域名") },
        { value: "module", label: t("Module ID", "模块 ID") },
      ]} />
      <input aria-label={t("Match value", "匹配值")} value={value} onChange={(e) => setValue(e.target.value)} />
      <Button disabled={!value.trim()} onClick={async () => {
        if (await save({ action: "addRule", selector })) setValue("");
      }}>{t("Add rule", "新增规则")}</Button>
    </div>
    {profile.rules.map(({ id, selector: s, identityId }) => <div key={id} className="tb-row">
      <span>{s.kind === "exactHost" ? s.authority : s.kind === "module" ? s.moduleId : "*." + s.suffix}
        {" → "}{profile.identities.find((i) => i.id === identityId)?.name ?? t("Choose identity", "需重新选择身份")}</span>
      <Button onClick={() => void save({ action: "deleteRule", ruleId: id })}>{t("Remove rule", "移除规则")}</Button>
    </div>)}
  </>;
}

function Identities(props: Panel) {
  const { state, identity, save, t } = props;
  const [name, setName] = useState(identity.name);
  const [draft, setDraft] = useState("");
  const [remove, setRemove] = useState(false);
  const profile = state.settings.profile;
  const primary = profile.defaultId === identity.id;
  const count = profile.rules.filter((r) => r.identityId === identity.id).length;
  return <>
    <div className="tb-row">
      <input aria-label={t("New identity", "新身份名称")} value={draft} maxLength={64}
        data-testid="bv2-new-identity" onChange={(e) => setDraft(e.target.value)} />
      <Button disabled={!draft.trim()} data-testid="bv2-create" onClick={async () => {
        if (await save({ action: "create", name: draft })) setDraft("");
      }}>{t("Create identity", "创建身份")}</Button>
    </div>
    <p>{t("New identities use direct mode. Your selection stays unchanged.", "新身份默认直连，创建后仍保留当前选择。")}</p>
    <div className="tb-row">
      <input aria-label={t("Identity name", "身份名称")} value={name} maxLength={64} onChange={(e) => setName(e.target.value)} />
      <Button disabled={!name.trim() || name === identity.name} onClick={() => void save({ action: "rename", name })}>
        {t("Rename", "重命名")}
      </Button>
      <Button disabled={primary || !identity.enabled} onClick={() => void save({ action: "setDefault" })}>
        {primary ? t("Default identity", "默认身份") : t("Set as default", "设为默认")}
      </Button>
      <Button disabled={primary} onClick={() => void save({ action: "enable", enabled: !identity.enabled })}>
        {identity.enabled ? t("Disable", "停用") : t("Enable", "启用")}
      </Button>
      <Button variant="danger" disabled={primary} onClick={() => setRemove(true)}>{t("Remove", "移除")}</Button>
    </div>
    {remove && <ConfirmDialog title={t("Remove identity", "移除身份")} danger
      message={identity.name + t(" will lose its settings and bookmarks. Rules requiring a new identity: ",
        " 的设置和书签将被移除。需重选身份的规则数为 ") + count}
      confirmLabel={t("Remove", "移除")} cancelLabel={t("Cancel", "取消")} onCancel={() => setRemove(false)}
      onConfirm={() => { setRemove(false); void save({ action: "remove" }); }} />}
    <label>{t("At startup", "启动时")}
      <ThemedSelect<Startup> label={t("At startup", "启动时")} value={profile.startup}
        onChange={(mode) => void save({ action: "startup", mode })} options={[
          { value: "ask", label: t("Ask before restoring", "恢复前询问") },
          { value: "newTab", label: t("Open a new tab", "新标签页") },
          { value: "chooseIdentity", label: t("Choose identity", "选择身份") },
          { value: "autoRestore", label: t("Restore after safety checks", "安全检查通过后恢复") },
        ]} />
    </label>
    <Rules {...props} />
  </>;
}

function Network({ identity, state, save, t }: Panel) {
  const route = identity.preferences.network;
  const saved = state.settings.custom[identity.id];
  const mode = route.mode === "direct" ? "none" : route.mode === "application" ? "app" : "custom";
  const [kind, setKind] = useState<Proxy["kind"]>(saved?.kind ?? "http");
  const [host, setHost] = useState(saved?.host ?? "");
  const [port, setPort] = useState(saved?.port.toString() ?? "");
  return <>
    <ThemedSelect<"none" | "app" | "custom"> testId="bv2-proxy-mode" label={t("Saved route", "已保存出口")}
      value={mode} onChange={(next) => void save({ action: "network", mode: next })} options={[
        { value: "none", label: t("Direct", "直连") },
        { value: "app", label: t("Follow application proxy", "跟随应用代理") },
        { value: "custom", label: t("Independent proxy", "独立代理") },
      ]} />
    {mode === "custom" && <>
      {route.mode === "reconfigure" && <p role="status">{t("Unconfigured. Connections blocked.", "未配置，已阻止连接。")}</p>}
      <div className="tb-row">
        <ThemedSelect label={t("Protocol", "类型")} value={kind} onChange={setKind} options={[
          { value: "http", label: "HTTP CONNECT" }, { value: "socks5", label: "SOCKS5" },
        ]} />
        <label>{t("Host", "主机")}<input value={host} onChange={(e) => setHost(e.target.value)} /></label>
        <label>{t("Port", "端口")}<input value={port} inputMode="numeric" maxLength={5} onChange={(e) => setPort(e.target.value)} /></label>
      </div>
      <div className="tb-row">
        <Button disabled={!host.trim() || !/^[0-9]+$/.test(port) || +port < 1 || +port > 65535}
          onClick={() => void save({ action: "saveProxy", kind, host, port: +port })}>{t("Save proxy", "保存代理")}</Button>
        <Button onClick={() => {
          setHost(saved?.host ?? ""); setPort(saved?.port.toString() ?? ""); setKind(saved?.kind ?? "http");
        }}>{t("Reset draft", "撤销编辑")}</Button>
      </div>
    </>}
    <p>{t("Connections and proxy tests are blocked until verification. No direct fallback.",
      "安全验收前，联网与代理测试均已阻止。代理失败不会回退直连。")}</p>
  </>;
}

function Privacy({ identity, save, t }: Panel) {
  const [confirm, setConfirm] = useState(false);
  return <>
    <p>{t("No site, pop-up or agent permissions have been granted.", "尚未授予站点、弹窗或 Agent 权限。")}</p>
    <Button variant="danger" disabled={!identity.bookmarks.length} onClick={() => setConfirm(true)}>
      {t("Clear bookmarks", "清除书签")} ({identity.bookmarks.length})
    </Button>
    {confirm && <ConfirmDialog title={t("Clear all bookmarks?", "清除全部书签？")} message={identity.name}
      danger confirmLabel={t("Clear", "清除")} cancelLabel={t("Cancel", "取消")} onCancel={() => setConfirm(false)}
      onConfirm={() => { setConfirm(false); void save({ action: "clearBookmarks" }); }} />}
  </>;
}

export function Settings({ group, ...panel }: Panel & { group: string }) {
  const { identity, save, state, t } = panel;
  switch (group) {
    case "browser-search": return <General {...panel} />;
    case "browser-identities": return <Identities {...panel} />;
    case "browser-network": return <Network {...panel} />;
    case "browser-data": return <Privacy {...panel} />;
    case "browser-downloads": return <>
      <Button aria-pressed={identity.preferences.showCompleted}
        onClick={() => void save({ action: "showCompleted", enabled: !identity.preferences.showCompleted })}>
        {identity.preferences.showCompleted ? t("Hide completed tasks", "隐藏已完成任务") : t("Show completed tasks", "显示已完成任务")}
      </Button>
      {panel.downloads ? <Downloads identityId={identity.id} hostInstance={state.hostInstance}
        service={panel.downloads} showCompleted={identity.preferences.showCompleted} t={t} /> :
        <p>{t("Web downloads are disabled.", "网页下载尚未开放。")}</p>}
    </>;
    default: return <>
      <p>Tao Browser {state.version} · {state.reason}</p>
      <p>{t("CEF, Chromium, GPU, sandbox and DNS coverage are unverified. WebRTC is disabled.",
        "CEF、Chromium、GPU、沙箱及 DNS 覆盖尚未验收。WebRTC 已关闭。")}</p>
    </>;
  }
}
