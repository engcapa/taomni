import { useEffect, useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { ConfirmDialog } from "../../../crates/taomni-plugin-api/frontend/ui/ConfirmDialog";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import { ThemedSelect } from "../../../crates/taomni-plugin-api/frontend/ui/ThemedSelect";
import type { Edit, Effective, Panel, Proxy } from "./control";
import { RouteDialog, RouteStatus, useReview } from "./Policy";

type Change = (edit: Edit, next: Effective) => Promise<boolean | undefined>;

function ProxyEditor({ identity, state, change, t, busy, close }: Panel & { close: () => void; change: Change }) {
  const saved = state.settings.custom[identity.id];
  const [kind, setKind] = useState<Proxy["kind"]>(saved?.kind ?? "http");
  const [host, setHost] = useState(saved?.host ?? "");
  const [port, setPort] = useState(saved?.port.toString() ?? "");
  const [confirm, setConfirm] = useState(false);
  const [failed, setFailed] = useState(false);
  const changed = host !== (saved?.host ?? "") || port !== (saved?.port.toString() ?? "") ||
    kind !== (saved?.kind ?? "http");
  const valid = host.trim() && !/[\s/@?#]/.test(host) && /^[0-9]{1,5}$/.test(port) && +port > 0 && +port <= 65535;
  function cancel() {
    if (busy) return;
    if (changed) setConfirm(true);
    else close();
  }
  async function submit() {
    if (!valid || busy || !changed) return;
    setFailed(false);
    const result = await change({ action: "saveProxy", kind, host, port: +port }, "proxy");
    if (result) close();
    else if (result === false) setFailed(true);
  }
  return <>
    <Modal title={t("Independent proxy", "独立代理") + " · " + identity.name}
      testId="bv2-proxy-editor" initialFocus='[data-testid="bv2-proxy-host"]' onCancel={cancel}
      footer={<>
        <Button disabled={busy} onClick={cancel} data-testid="bv2-proxy-cancel">{t("Cancel", "取消")}</Button>
        <Button variant="primary" disabled={!valid || !changed} busy={busy} data-testid="bv2-proxy-save"
          onClick={() => void submit()}>{t("Save proxy", "保存代理")}</Button>
      </>}>
      <div className="tb-control">
        <label>{t("Host", "主机")}<input data-testid="bv2-proxy-host" disabled={busy} value={host}
          autoComplete="off" maxLength={255} onChange={(e) => setHost(e.target.value)} /></label>
        <label>{t("Port", "端口")}<input data-testid="bv2-proxy-port" disabled={busy} value={port}
          inputMode="numeric" maxLength={5} onChange={(e) => setPort(e.target.value)} /></label>
        <ThemedSelect testId="bv2-proxy-kind" label={t("Protocol", "类型")} value={kind} onChange={setKind} disabled={busy}
          options={[{ value: "http", label: "HTTP CONNECT" }, { value: "socks5", label: "SOCKS5" }]} />
        <p>{t("Enter a host without credentials and a port from 1 to 65535.",
          "仅填写不含凭据的主机及 1 至 65535 之间的端口。")}</p>
        {failed && <p role="alert" data-testid="bv2-proxy-error">{t("Could not save. Review the draft or reload settings.",
          "保存失败，请检查草稿或重新读取设置。")}</p>}
      </div>
    </Modal>
    {confirm && <ConfirmDialog title={t("Discard proxy changes?", "放弃代理修改？")} message={identity.name}
      cancelLabel={t("Keep editing", "继续编辑")} confirmLabel={t("Discard", "放弃修改")} danger
      onCancel={() => setConfirm(false)} onConfirm={close} />}
  </>;
}

export function Network(props: Panel) {
  const { identity, state, save, t } = props;
  const route = identity.preferences.network;
  const saved = state.settings.custom[identity.id];
  const mode = route.mode === "direct" ? "none" : route.mode === "application" ? "app" : "custom";
  const network = state.networkStatus;
  const status = network?.identities[identity.id];
  const bound = status?.independent;
  const proxy = bound?.network ?? saved;
  const { IndependentProxyEditor } = props;
  const binding = JSON.stringify([state.hostInstance, identity.id, state.revision,
    network?.policyRevision, network?.applicationRevision, status?.routeRevision, status?.tabs, status?.downloads]);
  const review = useReview(binding);
  const [advanced, showAdvanced] = useState<string>();
  useEffect(() => { showAdvanced(undefined); }, [binding, IndependentProxyEditor]);
  const previous = status?.resolvedRoute ?? (route.mode === "direct" ? "direct" : route.mode === "manual" ? "proxy" :
    route.mode === "application" ? network?.applicationRoute ?? "blocked" : "blocked");
  const change: Change = async (item, next) => {
    if (!network || !status) return save(item);
    if (item.action === "resetNetwork" && route.mode === "direct") return save(item);
    if (!await review.review({ previous, next, tabs: status.tabs, downloads: status.downloads })) return;
    return save(item, { policyRevision: network.policyRevision, applicationRevision: network.applicationRevision,
      tabs: status.tabs, downloads: status.downloads, routeRevision: status.routeRevision });
  };
  const [editing, edit] = useState(false);
  const [resetting, reset] = useState(false);
  return <>
    <ThemedSelect<"none" | "app" | "custom"> testId="bv2-proxy-mode" label={t("Saved route", "已保存出口")}
      value={mode} disabled={props.busy || !!network?.repairRequired} onChange={(next) => {
        if (mode !== next) void change({ action: "network", mode: next },
          next === "none" ? "direct" : next === "app" ? network?.applicationRoute ?? "blocked" : proxy ? "proxy" : "blocked");
      }} options={[
        { value: "none", label: t("Direct", "直连") },
        { value: "app", label: t("Follow application proxy", "跟随应用代理") },
        { value: "custom", label: t("Independent proxy", "独立代理") },
      ]} />
    {mode === "app" && <p>{t("If the application proxy is off, this identity connects directly. Check Network settings.",
      "应用代理关闭时此身份将直连。请在网络设置中检查应用代理。")}</p>}
    {mode === "custom" && <div className="tb-row">
      {proxy ? <bdi data-testid="bv2-proxy-summary">{proxy.kind.toUpperCase()} · {proxy.host} · {proxy.port}
        {bound?.session && t(" · Saved session", " · 已保存会话")}
        {bound?.authenticated && t(" · Credentials configured", " · 已配置凭据")}
      </bdi> : <p role="status">{bound ? t("Saved proxy unavailable. Connections blocked.", "已保存代理不可用，已阻止连接。") :
        t("Unconfigured. Connections blocked.", "未配置，已阻止连接。")}</p>}
      <Button onClick={() => edit(true)} data-testid="bv2-proxy-edit">
        {bound ? t("Replace with an anonymous proxy", "替换为免认证代理") : t("Edit proxy", "编辑代理")}
      </Button>
      {IndependentProxyEditor && <Button data-testid="bv2-proxy-advanced" disabled={!identity.enabled || props.busy || !!network?.repairRequired}
        onClick={() => showAdvanced(binding)}>{t("Session or credentials", "会话或凭据")}</Button>}
    </div>}
    <RouteStatus {...props} />
    {status?.reviewRequired && status.resolvedRoute && status.resolvedRoute !== "blocked" &&
      <Button data-testid="bv2-review-saved-route"
        disabled={props.busy || !identity.enabled || !!network?.repairRequired || network?.transportPolicy === "unavailable"}
        onClick={() => void change({ action: "network", mode }, status.resolvedRoute!)}>
        {t("Review the saved route", "复核已保存的出口")}
      </Button>}
    <Button onClick={() => reset(true)} disabled={mode === "none" && !proxy && !bound} data-testid="bv2-proxy-reset">
      {t("Reset this identity’s network", "重置此身份网络")}
    </Button>
    {IndependentProxyEditor && advanced === binding && status && network && mode === "custom" &&
      <IndependentProxyEditor name={identity.name} target={{
        hostInstance: state.hostInstance, identityId: identity.id, revision: state.revision,
        review: { routeRevision: status.routeRevision, policyRevision: network.policyRevision,
          applicationRevision: network.applicationRevision, tabs: status.tabs, downloads: status.downloads },
      }} review={(endpoint, signal) => review.review({
        previous, next: "proxy", endpoint, tabs: status.tabs, downloads: status.downloads,
      }, signal)} close={saved => { showAdvanced(undefined); if (saved) props.reload?.(); }} />}
    {editing && <ProxyEditor {...props} change={change} close={() => edit(false)} />}
    {resetting && <ConfirmDialog title={t("Reset to direct mode?", "恢复直连？")}
      message={identity.name + t(" will lose its independent proxy. Application settings are unchanged.",
        " 的独立代理将被删除。应用代理设置保持不变。")} danger
      cancelLabel={t("Cancel", "取消")} confirmLabel={t("Reset", "重置")}
      onCancel={() => reset(false)} onConfirm={() => { reset(false); void change({ action: "resetNetwork" }, "direct"); }} />}
    <RouteDialog review={review} name={identity.name} t={t} />
  </>;
}
