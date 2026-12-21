import { Maximize2, Minimize2 } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow, isTauriRuntime, useT } from "../../../../src/lib/rdpViewerHost";
import type { RdpPanelProps } from "../../../../src/lib/rdpViewerContract";
import { type RdpNetworkInfo } from "./wire";
import { useRdpStore } from "./rdpStore";
import { RdpPanelView } from "./panel/RdpPanelView";
import type { ScaleMode } from "./panel/types";
import { useRdpAudio } from "./panel/useRdpAudio";
import { useRdpConnection } from "./panel/useRdpConnection";
import { useRdpInput } from "./panel/useRdpInput";

export default function RdpPanel({
  tabId,
  host,
  port,
  username,
  password,
  options,
  networkSettingsJson,
  visible,
  onDetach,
  chatToggle,
  detachedWindowControls,
}: RdpPanelProps) {
  const t = useT();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const imeInputRef = useRef<HTMLTextAreaElement>(null);
  const viewportRef = useRef<HTMLDivElement>(null);
  const initRef = useRef({ host, port, username, password, options, networkSettingsJson });
  const [scaleMode, setScaleMode] = useState<ScaleMode>("fit");
  const [remoteCursorCss, setRemoteCursorCss] = useState("default");
  const [maximized, setMaximized] = useState(false);
  // Server network characteristics for the floating connection bar, and a
  // counter that reveals the bar again (Ctrl+Alt+Home).
  const [network, setNetwork] = useState<RdpNetworkInfo | null>(null);
  const [barReveal, setBarReveal] = useState(0);

  const store = useRdpStore();
  const conn = store.connections[tabId];
  const audio = useRdpAudio({
    initRef,
  });
  const connection = useRdpConnection({
    visible,
    store,
    tabId,
    t,
    viewportRef,
    initRef,
    setRemoteCursorCss,
    canvasRef,
    audio,
    setNetwork,
    host,
    port,
    username,
    password,
    options,
    networkSettingsJson,
    conn,
  });

  /* ── View controls (local, never forwarded to the remote) ────────── */

  // The host owns OS fullscreen. Attached sessions only resize their panel.
  const currentFullscreen = detachedWindowControls?.osFullscreen ?? false;
  const toggleMaximize = useCallback(() => {
    setMaximized((value) => !value);
    setBarReveal((value) => value + 1);
  }, []);
  const toggleView = detachedWindowControls?.onToggleOsFullscreen ?? toggleMaximize;
  useEffect(() => {
    if (!visible || conn?.status !== "connected") setMaximized(false);
  }, [visible, conn?.status]);

  const minimizeWindow = useCallback(() => {
    if (!isTauriRuntime()) return;
    void getCurrentWindow()
      .minimize()
      .catch(() => { });
  }, []);
  const input = useRdpInput({
    connection,
    visible,
    conn,
    toggleView,
    setBarReveal,
    canvasRef,
    imeInputRef,
  });

  /* ── Render ──────────────────────────────────────────────────────── */

  const status = conn?.status ?? "disconnected";
  const stage = conn?.stage;
  const dims = conn ? `${conn.width}×${conn.height}` : "";
  const protocol = conn?.protocol ?? "";
  // The backend emits granular internal stage strings (e.g. "negotiating",
  // "credssp", "refresh-requested") that are useful as live progress while we
  // are still connecting, but read as noise once the desktop is up. Show the
  // stage only during connection so the badge settles to a clean
  // "Connected · TLS · 1920×1000" once the session is live.
  const showStage = status === "connecting" && !!stage;

  const canvasClass = useMemo(
    () => (scaleMode === "fit" ? "rdp-canvas rdp-canvas-fit" : "rdp-canvas rdp-canvas-one"),
    [scaleMode],
  );

  const hint = detachedWindowControls ? "" : " (F11)";
  const cycle = maximized
    ? { icon: <Minimize2 size={14} />, label: t("rdp.restore"), hint }
    : { icon: <Maximize2 size={14} />, label: t("rdp.maximize"), hint };

  return <RdpPanelView
    containerRef={containerRef}
    input={input}
    connection={connection}
    visible={visible}
    t={t}
    status={status}
    protocol={protocol}
    dims={dims}
    showStage={showStage}
    stage={stage}
    chatToggle={chatToggle}
    onDetach={onDetach}
    setScaleMode={setScaleMode}
    scaleMode={scaleMode}
    cycleView={toggleMaximize}
    cycle={cycle}
    detachedWindowControls={detachedWindowControls}
    currentFullscreen={currentFullscreen}
    conn={conn}
    host={host}
    network={network}
    barReveal={barReveal}
    minimizeWindow={minimizeWindow}
    maximized={maximized}
    viewportRef={viewportRef}
    canvasRef={canvasRef}
    canvasClass={canvasClass}
    imeInputRef={imeInputRef}
    remoteCursorCss={remoteCursorCss}
  />;
}
