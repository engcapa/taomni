import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import { ThemedSelect } from "../../../crates/taomni-plugin-api/frontend/ui/ThemedSelect";
import { TransportDetails, capabilityName, detail } from "./Capabilities";
import type { Panel, RouteLabel, RouteReview, SandboxPrompt, Translate } from "./control";

export function routeName(mode: RouteLabel, t: Translate) {
  return {
    direct: t("Direct", "直连"),
    proxy: t("Proxy", "代理"),
    blocked: t("Blocked", "已阻止"),
    application: t("Application proxy", "跟随应用代理"),
  }[mode];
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
    {data.endpoint && <p><bdi>{data.endpoint}</bdi></p>}
    <p>{t("Affected tabs", "关联标签")} {data.tabs} · {t("Active downloads", "活动下载")} {data.downloads}</p>
    <p>{t("Real-time communication can use network interfaces outside the web proxy and reveal your public IP to peers. Switching disconnects existing connections for this identity.",
      "实时通信可能使用网页代理以外的网络接口，向对端暴露出口 IP。切换会断开当前身份的现有连接。")}</p>
    <p>{t("Failed web proxy requests never retry directly. Review interrupted transfers before resuming.",
      "网页代理失败不会回退直连。中断的下载需复核后再继续。")}</p>
  </Modal>;
}

// A frame callback may run while React still has the opener or its fieldset
// disabled. Restore focus after the local commit, unless the user moved on.
function useDiagnosticFocus(busy: boolean) {
  const [request, restore] = useState<{ from: HTMLButtonElement; target: () => HTMLElement | null | undefined }>();
  useLayoutEffect(() => {
    if (!request || busy) return;
    restore(undefined);
    const doc = request.from.ownerDocument;
    const target = request.target();
    if (target?.isConnected && target.ownerDocument === doc && !target.matches(":disabled") &&
        (doc.activeElement === doc.body || doc.activeElement === request.from)) target.focus();
  }, [busy, request]);
  return restore;
}

// A diagnostic page always belongs to a separate native window. Keep a
// matching exit control in the ordinary workbench as its pages change.
export function DiagnosticNotice({ state, busy, t, save, settings }: Panel & { settings: () => void }) {
  const restoreFocus = useDiagnosticFocus(busy);
  const current = state.networkStatus?.diagnostics;
  if (!current) return null;
  const remaining = current.windows.filter((row) => row.status !== "failed");
  if (!remaining.length && !current.pendingCleanup) return null;
  return <div className="tb-notice tb-diagnostic" data-testid="bv2-diagnostic-warning" role="status">
    {remaining.map((item, index) => <div key={item.id}>
      <span>{index + 1} · {item.status === "unsandboxed" ?
        t("Separate temporary window · Sandbox off", "独立临时窗口 · 沙箱已关闭") :
        t("Verifying the diagnostic process…", "正在核实诊断进程…")}</span>
      <Button data-testid="bv2-diagnostic-stop" disabled={busy} onClick={async (event) => {
        const from = event.currentTarget;
        const parent = from.closest<HTMLElement>(".tb-workspace");
        if (await save({ action: "stopDiagnostic", id: item.id })) {
          restoreFocus({ from, target: () => parent?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]') });
        }
      }}>{t("End diagnostics", "结束诊断")}</Button>
    </div>)}
    {!!current.pendingCleanup && <Button data-testid="bv2-open-cleanup" onClick={settings} disabled={busy}>
      {t("Review pending cleanup", "检查待清理资料")} · {current.pendingCleanup}
    </Button>}
  </div>;
}

export function Sandbox({ state, save, busy, t, identity, requestDiagnostics, reload }: Panel) {
  const status = state.networkStatus;
  const engine = status?.identities[identity.id]?.actualSandbox ?? "unknown";
  const capability = status?.capabilities.sandboxDiagnostic;
  const route = status?.identities[identity.id];
  const diagnostics = status?.diagnostics;
  const [prompt, setPrompt] = useState(false);
  const [failed, setFailed] = useState(false);
  const pending = useRef<AbortController | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const restoreFocus = useDiagnosticFocus(busy || prompt);
  const canStart = !!requestDiagnostics && !!status && !!route && identity.enabled && !route.diagnosticBlocked &&
    !status.repairRequired && status.diagnosticAvailable && capability?.state === "available";
  useEffect(() => {
    setPrompt(false);
    setFailed(false);
    return () => {
      pending.current?.abort();
      pending.current = null;
    };
  }, [identity.id, state.hostInstance, state.revision, status?.policyRevision, route?.routeRevision, canStart]);
  async function start(from: HTMLButtonElement) {
    if (!requestDiagnostics || !canStart || busy || pending.current || !route) return;
    const request = new AbortController();
    pending.current = request;
    setPrompt(true);
    setFailed(false);
    try {
      const opened = await requestDiagnostics({ identityId: identity.id, hostInstance: state.hostInstance,
        revision: state.revision, routeRevision: route.routeRevision }, request.signal);
      if (opened && !request.signal.aborted) reload?.();
    } catch {
      if (!request.signal.aborted) setFailed(true);
    } finally {
      if (pending.current === request) {
        pending.current = null;
        setPrompt(false);
        restoreFocus({ from, target: () => button.current });
      }
    }
  }
  async function end(from: HTMLButtonElement, edit: { action: "stopDiagnostic"; id: string } | { action: "retryCleanup" }) {
    if (busy || pending.current) return;
    if (await save(edit)) restoreFocus({ from, target: () => button.current });
  }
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
    <p data-testid="bv2-sandbox-scope">{t("Shared by all browser identities on this device. Applies at the next engine launch.",
      "本机所有浏览器身份共用，下次启动生效。")}</p>
    <p role="status" data-testid="bv2-sandbox-actual" data-state={engine}>
      {t("Current sandbox", "实际沙箱")} · {engine === "notRunning" ? t("Not running", "未启动") :
        engine === "enabled" ? t("Verified on", "已核实启用") : t("Unknown", "未知")}
    </p>
    <p data-testid="bv2-diagnostic-capability">
      {t("Unsandboxed diagnostics", "无沙箱诊断")} · {capabilityName(capability?.state ?? "unknown", t)}
      {capability?.reason && " · " + detail(capability.reason, t)}
    </p>
    {route?.diagnosticBlocked && route.diagnosticBlocked !== capability?.reason &&
      <p>{detail(route.diagnosticBlocked, t)}</p>}
    {prompt && <p role="status" data-testid="bv2-diagnostic-pending">
      {t("Waiting for the desktop confirmation…", "等待桌面确认…")}
    </p>}
    <Button ref={button} data-testid="bv2-diagnostic-start" busy={prompt} disabled={busy || !canStart}
      onClick={(event) => void start(event.currentTarget)}>{t("Start diagnostics now", "立即开始诊断")}</Button>
    {failed && <p role="alert">{t("The native dialog or diagnostic launch failed. Check the route and retry.",
      "原生确认框或诊断启动失败，请检查出口后重试。")}</p>}
    {diagnostics?.windows.map((item, index) => <div className="tb-row" key={item.id}>
      <span role="status" data-testid="bv2-diagnostic-window">{index + 1} · {item.status === "verifying"
        ? t("Verifying the diagnostic process…", "正在核实诊断进程…")
        : item.status === "unsandboxed" ? t("Sandbox off · temporary diagnostics", "沙箱已关闭 · 临时诊断窗口")
          : t("Diagnostics failed. Verify the runtime and retry.", "诊断失败，请检查运行环境后重试。")}</span>
      <Button data-testid="bv2-diagnostic-stop" disabled={busy || prompt}
        onClick={(event) => void end(event.currentTarget, { action: "stopDiagnostic", id: item.id })}>
        {item.status === "failed" ? t("Dismiss", "关闭提示") : t("End diagnostics", "结束诊断")}
      </Button>
    </div>)}
    {!!diagnostics?.pendingCleanup && <div className="tb-row">
      <span role="alert">{t("Temporary profiles awaiting safe cleanup", "待安全清理的临时资料")} {diagnostics.pendingCleanup}</span>
      <Button data-testid="bv2-cleanup-retry" disabled={busy || prompt}
        onClick={(event) => void end(event.currentTarget, { action: "retryCleanup" })}>
        {t("Retry cleanup", "重试清理")}
      </Button>
    </div>}
  </>;
}

export function RouteStatus(panel: Panel) {
  const { state, identity, t, reload, busy } = panel;
  const network = state.networkStatus;
  const status = network?.identities[identity.id];
  const policy = network?.transportPolicy;
  const actual = status?.effectiveRoute;
  return <>
    {status?.resolvedRoute && <p data-testid="bv2-resolved-route" data-route={status.resolvedRoute}>
      {t("Route for the next connection", "下次连接出口")} · {routeName(status.resolvedRoute, t)}
    </p>}
    <p role="status" data-testid="bv2-effective-route" data-route={actual ?? "unknown"}
      data-review-required={status?.reviewRequired}>
      {t("Effective route", "实际出口")} · {actual === "notRunning" ? t("Not running", "未启动")
        : actual === "unknown" || !actual ? t("Unknown", "未知") : routeName(actual, t)}
      {status?.reviewRequired && " · " + t("Review required", "待复核")}
    </p>
    <p data-testid="bv2-transport-policy" data-policy={policy}>
      {t("Transport policy", "传输策略")} · {policy === "chromeDefault" ? t("Chrome defaults", "Chrome 默认") :
        policy === "restrictedFixture" ? t("Restricted transport", "受限传输") : t("Unverified", "未验证")}
    </p>
    <p>{t("Web requests never fall back to direct on proxy failure. WebRTC may connect outside the web proxy.",
      "网页代理失败不会回退直连。WebRTC 可能使用网页代理以外的网络接口。")}</p>
    <TransportDetails {...panel} />
    {status?.reason && <div className="tb-row">
      <span role="status" style={{ userSelect: "text" }}>{t("Connection unavailable", "连接不可用")} · {detail(status.reason, t)}</span>
      <Button onClick={reload} disabled={busy} data-testid="bv2-route-retry">{t("Recheck route", "重新检查出口")}</Button>
    </div>}
  </>;
}
