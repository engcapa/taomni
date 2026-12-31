import { useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { ConfirmDialog } from "../../../crates/taomni-plugin-api/frontend/ui/ConfirmDialog";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import { ThemedSelect } from "../../../crates/taomni-plugin-api/frontend/ui/ThemedSelect";
import type { Panel, Proxy } from "./control";

function ProxyEditor({ identity, state, save, t, busy, close }: Panel & { close: () => void }) {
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
    if (await save({ action: "saveProxy", kind, host, port: +port })) close();
    else setFailed(true);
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
        <ThemedSelect label={t("Protocol", "类型")} value={kind} onChange={setKind} disabled={busy}
          options={[{ value: "http", label: "HTTP CONNECT" }, { value: "socks5", label: "SOCKS5" }]} />
        <p>{t("Enter a host without credentials and a port from 1 to 65535.",
          "仅填写不含凭据的主机及 1 至 65535 之间的端口。")}</p>
        {failed && <p role="alert">{t("Could not save. Review the draft or reload settings.",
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
  const [editing, edit] = useState(false);
  const [resetting, reset] = useState(false);
  return <>
    <ThemedSelect<"none" | "app" | "custom"> testId="bv2-proxy-mode" label={t("Saved route", "已保存出口")}
      value={mode} onChange={(next) => void save({ action: "network", mode: next })} options={[
        { value: "none", label: t("Direct", "直连") },
        { value: "app", label: t("Follow application proxy", "跟随应用代理") },
        { value: "custom", label: t("Independent proxy", "独立代理") },
      ]} />
    {mode === "app" && <p>{t("If the application proxy is off, this identity connects directly. Check Network settings.",
      "应用代理关闭时此身份将直连。请在网络设置中检查应用代理。")}</p>}
    {mode === "custom" && <div className="tb-row">
      {saved ? <bdi>{saved.kind.toUpperCase()} · {saved.host} · {saved.port}</bdi> :
        <p role="status">{t("Unconfigured. Connections blocked.", "未配置，已阻止连接。")}</p>}
      <Button onClick={() => edit(true)} data-testid="bv2-proxy-edit">{t("Edit proxy", "编辑代理")}</Button>
    </div>}
    <p>{t("Connections and proxy tests are blocked until verification. No direct fallback.",
      "安全验收前，联网与代理测试均已阻止。代理失败不会回退直连。")}</p>
    <Button onClick={() => reset(true)} disabled={mode === "none" && !saved} data-testid="bv2-proxy-reset">
      {t("Reset this identity’s network", "重置此身份网络")}
    </Button>
    {editing && <ProxyEditor {...props} close={() => edit(false)} />}
    {resetting && <ConfirmDialog title={t("Reset to direct mode?", "恢复直连？")}
      message={identity.name + t(" will lose its independent proxy. Application settings are unchanged.",
        " 的独立代理将被删除。应用代理设置保持不变。")} danger
      cancelLabel={t("Cancel", "取消")} confirmLabel={t("Reset", "重置")}
      onCancel={() => reset(false)} onConfirm={() => { reset(false); void save({ action: "resetNetwork" }); }} />}
  </>;
}
