import { useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { ConfirmDialog } from "../../../crates/taomni-plugin-api/frontend/ui/ConfirmDialog";
import { ThemedSelect } from "../../../crates/taomni-plugin-api/frontend/ui/ThemedSelect";
import { DeviceDetails } from "./Capabilities";
import { SiteDenials } from "./Devices";
import { Downloads } from "./Downloads";
import { Sandbox } from "./Policy";
import { Network } from "./Network";
import type { Panel, Selector, Startup, Translate } from "./control";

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
      <Button data-testid="bv2-remove-identity" variant="danger" disabled={primary} onClick={() => setRemove(true)}>{t("Remove", "移除")}</Button>
    </div>
    {remove && <ConfirmDialog title={t("Remove identity", "移除身份")} danger
      message={identity.name + t(" will lose its settings and bookmarks. Rules requiring a new identity: ",
        " 的设置和书签将被移除。需重选身份的规则数为 ") + count}
      confirmLabel={t("Remove", "移除")} cancelLabel={t("Cancel", "取消")} onCancel={() => setRemove(false)}
      onConfirm={() => { setRemove(false); void save({ action: "remove" }); }} />}
    <label>{t("At startup", "启动时")}
      <ThemedSelect<Startup> testId="bv2-startup-mode" label={t("At startup", "启动时")} value={profile.startup}
        onChange={(mode) => void save({ action: "startup", mode })} options={[
          { value: "ask", label: t("Ask before restoring", "恢复前询问") },
          { value: "newTab", label: t("Open a new tab", "新标签页") },
          { value: "chooseIdentity", label: t("Choose identity", "选择身份") },
          { value: "autoRestore", label: t("Restore after safety checks", "安全检查通过后恢复") },
        ]} />
    </label>
    {profile.startup === "autoRestore" && <p data-testid="bv2-startup-note">
      {t("Save the last eligible HTTPS address per identity on this device. Reopen it from a new tab after review. Private tabs, forms and query strings are excluded.",
        "本机为每个身份保留最近一个可恢复的 HTTPS 地址。下次从新标签页复核后打开。无痕标签、表单提交和带查询参数的地址均不保存。")}
    </p>}
    <Rules {...props} />
  </>;
}

function Privacy(props: Panel) {
  const { identity, save, t } = props;
  const [confirm, setConfirm] = useState(false);
  return <>
    <DeviceDetails {...props} />
    <SiteDenials {...props} />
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
      {panel.downloads && <p>{t(
        "Pause or cancel transfers here. To recover a verified partial after restart, request the same file from the original site and choose Resume.",
        "可在此暂停或取消下载。重启后，从原站重新请求同一文件，再选择继续，以恢复已校验的分片。")}</p>}
      {panel.downloads ? <Downloads identityId={identity.id} hostInstance={state.hostInstance}
        service={panel.downloads} showCompleted={identity.preferences.showCompleted} t={t} /> :
        <p>{t("Web downloads are disabled.", "网页下载尚未开放。")}</p>}
    </>;
    default: return <>
      <p data-testid="bv2-host-version">Tao Browser {state.version}{state.reason && " · " + state.reason}</p>
      <Sandbox {...panel} />
    </>;
  }
}
