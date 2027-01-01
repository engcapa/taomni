import { useEffect, useRef, useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import { ThemedSelect } from "../../../crates/taomni-plugin-api/frontend/ui/ThemedSelect";
import type { Capability, Panel, RouteLabel, RouteReview, SandboxPrompt, Translate } from "./control";

export function routeName(mode: RouteLabel, t: Translate) {
  return {
    direct: t("Direct", "直连"),
    proxy: t("Proxy", "代理"),
    blocked: t("Blocked", "已阻止"),
    application: t("Application proxy", "跟随应用代理"),
  }[mode];
}

export function capabilityName(state: Capability["state"], t: Translate) {
  return {
    available: t("Available", "可用"),
    unsupported: t("Unsupported", "不支持"),
    denied: t("Denied", "已拒绝"),
    unknown: t("Unknown", "未知"),
  }[state];
}

export function useReview(binding: string) {
  const [data, setData] = useState<RouteReview>();
  const waiting = useRef<((accepted: boolean) => void) | null>(null);
  function finish(accepted: boolean) {
    const reply = waiting.current;
    waiting.current = null;
    setData(undefined);
    reply?.(accepted);
  }
  useEffect(() => {
    setData(undefined);
    return () => {
      waiting.current?.(false);
      waiting.current = null;
    };
  }, [binding]);
  function review(next: RouteReview, signal?: AbortSignal) {
    if (waiting.current || signal?.aborted) return Promise.resolve(false);
    setData(next);
    return new Promise<boolean>((resolve) => {
      const stop = () => finish(false);
      waiting.current = (accepted) => {
        signal?.removeEventListener("abort", stop);
        resolve(accepted);
      };
      signal?.addEventListener("abort", stop, { once: true });
    });
  }
  return { data, finish, review };
}

export function RouteDialog({ review, name, t }: {
  review: ReturnType<typeof useReview>; name: string; t: Translate;
}) {
  const data = review.data;
  if (!data) return null;
  return <Modal role="alertdialog" testId="bv2-route-review" title={t("Review network change", "复核网络切换")}
    initialFocus='[data-testid="bv2-route-cancel"]' onCancel={() => review.finish(false)}
    footer={<>
      <Button data-testid="bv2-route-cancel" onClick={() => review.finish(false)}>{t("Not now", "暂不切换")}</Button>
      <Button data-testid="bv2-route-accept" variant="primary" onClick={() => review.finish(true)}>
        {t("Switch and reconnect", "切换并重新连接")}
      </Button>
    </>}>
    <p><bdi>{name}</bdi> · {routeName(data.previous, t)} → {routeName(data.next, t)}</p>
    <p>{t("Affected tabs", "关联标签")} {data.tabs} · {t("Active downloads", "活动下载")} {data.downloads}</p>
    <p>{t("Real-time communication can use network interfaces outside the web proxy and reveal your public IP to peers. Switching disconnects existing connections for this identity.",
      "实时通信可能使用网页代理以外的网络接口，向对端暴露出口 IP。切换会断开当前身份的现有连接。")}</p>
    <p>{t("Failed web proxy requests never retry directly. Review interrupted transfers before resuming.",
      "网页代理失败不会回退直连。中断的下载需复核后再继续。")}</p>
  </Modal>;
}

export function Sandbox({ state, save, busy, t, identity }: Panel) {
  const status = state.networkStatus;
  const engine = status?.identities[identity.id]?.actualSandbox ?? "unknown";
  const capability = status?.capabilities.sandboxDiagnostic;
  return <>
    <h3>{t("Diagnostics", "诊断")}</h3>
    <ThemedSelect<SandboxPrompt> testId="bv2-sandbox-prompt" label={t("Chromium sandbox", "浏览器沙箱")}
      value={status?.sandboxPreference ?? "always"} disabled={busy || !status || status.repairRequired}
      onChange={(value) => {
        if (status && !busy && value !== status.sandboxPreference) {
          void save({ action: "setSandboxPrompt", value, policyRevision: status.policyRevision });
        }
      }} options={[
        { value: "always", label: t("Always enable the sandbox", "始终启用沙箱") },
        { value: "askEachLaunch", label: t("Ask about unsandboxed diagnostics at each launch", "每次询问是否启动无沙箱诊断") },
      ]} />
    <p>{t("Shared by all browser identities on this device. Applies at the next engine launch.",
      "本机所有浏览器身份共用，下次启动生效。")}</p>
    <p role="status" data-testid="bv2-sandbox-actual">
      {t("Current sandbox", "实际沙箱")} · {engine === "notRunning" ? t("Not running", "未启动") :
        engine === "enabled" ? t("Verified on", "已核实启用") : t("Unknown", "未知")}
    </p>
    <p data-testid="bv2-diagnostic-capability">
      {t("Unsandboxed diagnostics", "无沙箱诊断")} · {capabilityName(capability?.state ?? "unknown", t)}
      {capability?.reason && " · " + capability.reason}
    </p>
    <Button data-testid="bv2-diagnostic-start" disabled>{t("Start diagnostics now", "立即开始诊断")}</Button>
  </>;
}

export function RouteStatus({ state, identity, t, reload, busy }: Panel) {
  const network = state.networkStatus;
  const status = network?.identities[identity.id];
  const policy = network?.transportPolicy;
  return <>
    <p role="status" data-testid="bv2-effective-route">
      {t("Effective route", "实际出口")} · {routeName(status?.effectiveRoute ?? "blocked", t)}
      {status?.reviewRequired && " · " + t("Review required", "待复核")}
    </p>
    <p data-testid="bv2-transport-policy">
      {t("Transport policy", "传输策略")} · {policy === "chromeDefault" ? t("Chrome defaults", "Chrome 默认") :
        policy === "restrictedFixture" ? t("Restricted test network", "受限测试网络") : t("Unverified", "未验证")}
    </p>
    <p>{t("Web requests never fall back to direct on proxy failure. WebRTC may connect outside the web proxy.",
      "网页代理失败不会回退直连。WebRTC 可能使用网页代理以外的网络接口。")}</p>
    {status?.reason && <div className="tb-row">
      <span role="status" style={{ userSelect: "text" }}>{t("Connection unavailable", "连接不可用")} · {status.reason}</span>
      <Button onClick={reload} disabled={busy} data-testid="bv2-route-retry">{t("Recheck route", "重新检查出口")}</Button>
    </div>}
  </>;
}
