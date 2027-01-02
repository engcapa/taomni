import type { Capability, Panel, Translate } from "./control";

export function capabilityName(state: Capability["state"], t: Translate) {
  return {
    available: t("Available", "可用"),
    unsupported: t("Unsupported", "不支持"),
    denied: t("Denied", "已拒绝"),
    unknown: t("Unknown", "未知"),
  }[state];
}

// The host sends stable reason codes only. Do not render a URL, path, raw
// exception, local endpoint or operating system error in this surface.
export function detail(reason: string | undefined, t: Translate) {
  switch (reason) {
    case "authenticated-route": return t("Diagnostics cannot use a proxy requiring credentials.", "诊断不能使用需要凭据的代理。");
    case "requires-confirmation": return t("Requires confirmation each time", "每次启动需单独确认");
    case "requires-packet-filter": return t("Network isolation is unavailable on this system.", "系统缺少所需的网络隔离能力。");
    case "requires-registered-peer-and-wfp": return t("Requires a verified network filter and approved peers.", "需核实网络筛选器并批准对端。");
    case "appcontainer-bootstrap-required": return t("This Windows build requires AppContainer.", "此 Windows 版本要求启用 AppContainer。");
    case "namespace-sdk-requires-sandbox": return t("This Linux engine requires its namespace sandbox.", "当前 Linux 引擎要求启用命名空间沙箱。");
    case "signed-helper-sandbox-required": return t("This signed macOS helper requires the sandbox.", "此 macOS 签名辅助进程要求启用沙箱。");
    case "application-proxy-unavailable": return t("Check the application proxy and unlock its credentials.", "请检查应用代理并解锁凭据。");
    case "restricted-comparison": return t("This signed control requires the sandbox.", "此签名对照组要求启用沙箱。");
    case "independent-proxy-unavailable": return t("Unlock the Vault or check the saved proxy session.", "请解锁凭据库或检查已保存的代理会话。");
    case "custom-proxy-missing": return t("Set the host and port for this identity.", "请填写此身份的代理主机和端口。");
    case "identity-disabled": return t("Enable this identity to browse.", "启用此身份后才能浏览。");
    case "user-namespace-unavailable": return t("User namespaces are unavailable.", "用户命名空间不可用。");
    case "private-network-unavailable": return t("An isolated network interface is required.", "缺少隔离的网络接口。");
    case "requires-interactive-user":
    case "non-root-required": return t("Start the desktop as a regular user.", "请使用普通用户启动桌面应用。");
    case "wayland-unavailable":
    case "display-unavailable":
    case "appkit-session-unavailable": return t("Check the local graphical session.", "请检查本地图形会话。");
    case "route-unavailable": return t("Check this route before retrying.", "请检查当前出口后重试。");
    case "engine-startup-failed": return t("Engine startup failed. Check the sandbox and retry from the tab.",
      "引擎启动失败，请检查沙箱后从原标签重试。");
    case "G-CEF-01": return t("Sandbox and graphics verification required", "须核实沙箱和图形环境") + " · G-CEF-01";
    case "awaiting-engine-receipts": return t("Awaiting engine verification", "待引擎核实");
    default: return reason ? t("Check platform support and try again.", "请检查平台支持情况后重试。") : "";
  }
}

function Row({ id, title, children }: { id: string; title: string; children: string }) {
  return <div data-testid={"bv2-capability-" + id}><dt>{title}</dt><dd>{children}</dd></div>;
}

export function TransportDetails({ state, identity, t }: Panel) {
  const status = state.networkStatus;
  if (!status) return null;
  const caps = status.capabilities;
  const route = status.identities[identity.id];
  const proxy = (route?.resolvedRoute ?? route?.effectiveRoute) === "proxy";
  const disabled = status.transportPolicy !== "chromeDefault";
  const negotiated = t("Negotiated per connection", "按连接协商");
  const pending = t("No verified connection", "尚无已核实连接");
  function message(cap: Capability | undefined, active: string) {
    if (cap?.state === "unsupported" || cap?.state === "denied") {
      return [capabilityName(cap.state, t), detail(cap.reason, t)].filter(Boolean).join(" · ");
    }
    if (disabled || route?.reason || route?.reviewRequired) return pending;
    if (cap?.reason === "requires-registered-peer-and-wfp") return detail(cap.reason, t);
    return active;
  }
  return <dl className="tb-capabilities">
    <Row id="rtc" title={t("WebRTC data channels", "WebRTC 数据通道")}>
      {message(caps.webRtc, t("Independent of microphone and camera access", "独立于麦克风和摄像头权限"))}
    </Row>
    <Row id="h3" title="QUIC / HTTP/3">
      {message(caps.webTransport, proxy ? t("No direct retry through a web proxy", "使用网页代理时不回退直连") : negotiated)}
    </Row>
    <Row id="transport" title="WebTransport">
      {message(caps.webTransport, proxy ? t("Dedicated HTTP/3 sessions require a direct route", "专用 HTTP/3 会话需要直连出口") : negotiated)}
    </Row>
  </dl>;
}

export function DeviceDetails({ state, identity, t }: Panel) {
  const status = state.networkStatus;
  if (!status) return null;
  const rules = status.identities[identity.id]?.denials;
  const devices = [
    ["camera", t("Camera", "摄像头")],
    ["microphone", t("Microphone", "麦克风")],
    ["screen", t("Screen sharing", "屏幕共享")],
  ] as const;
  return <dl className="tb-capabilities">
    {devices.map(([name, title]) => {
      const cap = status.capabilities[name] ?? status.capabilities.devices;
      const count = rules?.filter((r) => r.device === name).length;
      const unavailable = cap?.state === "denied" || cap?.state === "unsupported";
      const content = rules === null ? t("Site rules unavailable", "站点规则不可用")
        : unavailable ? capabilityName(cap.state, t)
        : name === "screen" ? t("Choose each time", "每次单独选择")
        : t("Ask on request, subject to system permission", "申请时询问，须获系统许可");
      return <Row key={name} id={name} title={title}>
        {count ? content + " · " + t("Blocked sites", "已阻止站点") + " " + count : content}
      </Row>;
    })}
  </dl>;
}
