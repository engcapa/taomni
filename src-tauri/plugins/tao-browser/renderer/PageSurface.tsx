import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { Search, X } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { PageContextMenu, type Location } from "./PageContextMenu";
import { isMac, type Hit, type SourceAction, type ToolDispatch, type ToolStatus } from "./pageTools";
import type { MediaState, Reply } from "./media";
import { copyPageLink, keyMask, PointerClicks, scrollDistance, type MenuAction, type MenuRequest } from "./pageInput";
import type { PageCursor } from "./pageCursors";
import type { Translate } from "./control";
import type { DialogReply, WebDialog } from "./webDialogs";
import { WebDialogPrompt } from "./WebDialogPrompt";

// Only an authenticated native owner may supply a PagePort. The page receives
// pixels and input only. There is no renderer URL, DOM, script or JS bridge.
export type Binding = {
  hostInstance: string; generation: string; windowInstance: string; surfaceId: string;
  identityId: string; routeRevision: number;
};
export type Status = { loading: boolean; canBack: boolean; canForward: boolean; origin: string; address?: string };
type Event = {
  owner: Binding; sequence: number;
} & (
  | { kind: "context"; menu: MenuRequest }
  | { kind: "cursor"; shape: PageCursor }
  | { kind: "newTab"; address: string; background: boolean; document: number }
  | { kind: "media"; media: MediaState }
  | { kind: "tools"; tools: ToolStatus }
  | { kind: "status"; status: Status }
  | { kind: "address"; address: string; origin: string }
  | { kind: "dialog"; dialog?: WebDialog }
  | { kind: "navigation"; outcome: "certificate" | "proxy" | "network" | null }
  | { kind: "paint"; width: number; height: number; bgra: Uint8Array; frame: number }
  | { kind: "revoked" | "crashed" }
);
type Input =
  | { kind: "focus"; focused: boolean }
  | { kind: "key"; code: string; keyCode: number; down: boolean; modifiers: number }
  | { kind: "ime"; text: string; commit: boolean }
  | { kind: "menuAction"; token: number; document: number; action: MenuAction }
  | { kind: "wheel"; x: number; y: number; dx: number; dy: number; buttons?: number; modifiers?: number }
  | { kind: "pointer"; x: number; y: number; button: number; buttons?: number; modifiers?: number;
      clicks?: number; action: "down" | "up" | "move" };
export type PagePort = {
  owner: Binding;
  preedit?: (target: HTMLTextAreaElement | null) => void;
  navigate: (address: string, revision: number, signal: AbortSignal) => Promise<void>;
  subscribe: (receive: (event: Event) => void) => () => void;
  send: (input: Input) => void;
  acknowledge: (frame: number) => void;
  visible: (visible: boolean, width: number, height: number, source?: number) => void;
  source?: (action: SourceAction, doc: number, dark?: boolean) => boolean;
  tool?: ToolDispatch;
  media?: Reply;
  dialog?: DialogReply;
  hit?: (x: number, y: number, frame: number) => Hit | undefined;
  command: (action: "back" | "forward" | "stop" | "reload" | "find" | "findPrevious" | "endFind" | "zoomIn" | "zoomOut" | "zoomReset", text?: string) => void;
  close: (force: boolean) => Promise<boolean>;
};
export function sameOwner(a: Binding, b: Binding) {
  return a.hostInstance === b.hostInstance && a.generation === b.generation && a.surfaceId === b.surfaceId
    && a.windowInstance === b.windowInstance && a.identityId === b.identityId && a.routeRevision === b.routeRevision;
}

export function pixels(width: number, height: number, bytes: Uint8Array) {
  if (!Number.isInteger(width) || !Number.isInteger(height) || width < 1 || width > 4096 ||
    height < 1 || height > 4096 || bytes.length !== width * height * 4) throw Error("invalid-frame");
  const rgba = new Uint8ClampedArray(bytes.length);
  for (let n = 0; n < bytes.length; n += 4) {
    rgba[n] = bytes[n + 2];
    rgba[n + 1] = bytes[n + 1];
    rgba[n + 2] = bytes[n];
    rgba[n + 3] = 255;
  }
  return rgba;
}

export function PageSurface({ port, active, t, onRevoked, onStatus, onVisit, finding, endFind,
  tools, onTools, dispatch, source, sourceReady, onMedia, onNewTab }: {
  onNewTab?: (address: string, background: boolean, document: number) => void;
  onMedia?: (media: MediaState) => void;
  source?: number;
  sourceReady?: boolean;
  port: PagePort;
  active: boolean;
  t: Translate;
  tools?: ToolStatus;
  onTools?: (tools: ToolStatus) => void;
  dispatch?: ToolDispatch;
  onRevoked?: () => void;
  onStatus?: (status: Status) => void;
  onVisit?: (origin: string) => void;
  finding?: boolean;
  endFind?: () => void;
}) {
  const mount = useId();
  const newTab = useRef(onNewTab);
  newTab.current = onNewTab;
  const canvas = useRef<HTMLCanvasElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const [failed, setFailed] = useState(false);
  const [context, setContext] = useState<Location>();
  const [copyFailed, setCopyFailed] = useState(false);
  const clicks = useRef(new PointerClicks());
  const pressed = useRef(new Set<string>());
  const present = useRef<(menu: MenuRequest) => void>(() => {});
  const secondary = useRef<number | null>(null);
  useEffect(() => {
    setContext(undefined);
    setCopyFailed(false);
    clicks.current.reset();
    secondary.current = null;
  }, [port, active, tools?.document, failed, source]);
  const composing = useRef(false);
  const toolsOpen = useRef(false);
  useLayoutEffect(() => {
    const wasOpen = toolsOpen.current;
    if (tools) toolsOpen.current = tools.open;
    if (!active || !tools || !wasOpen || tools.open || source || failed || composing.current) return;
    const doc = field.current?.ownerDocument;
    const focus = doc?.activeElement;
    if (doc && (focus === doc.body || focus === field.current ||
        focus?.closest('[data-testid="bv2-more"]'))) field.current?.focus();
  }, [active, tools, source, failed]);
  const [status, setStatus] = useState<Status>();
  const [dialog, setDialog] = useState<WebDialog>();
  const [documentSequence, setDocumentSequence] = useState(0);
  const [loadError, setLoadError] = useState<"certificate" | "proxy" | "network" | null>(null);
  const [query, setQuery] = useState("");
  const search = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!active || !finding) return;
    search.current?.focus();
    search.current?.select();
    return () => port.command("endFind");
  }, [port, active, finding, source]);
  function dismissFind() {
    setQuery("");
    endFind?.();
    field.current?.focus();
  }
  const visible = useRef(false);
  const lastComposition = useRef<string | null>(null);
  const pendingCommit = useRef<string | null>(null);
  useEffect(() => {
    const target = field.current;
    if (!target || !active || failed) return;
    const wheel = (e: WheelEvent) => {
      const coord = point(e);
      if (!coord) return;
      setContext(undefined);
      e.preventDefault();
      const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? target.clientHeight : 1;
      port.send({ kind: "wheel", dx: scrollDistance(e.deltaX, unit), dy: scrollDistance(e.deltaY, unit),
        modifiers: keyMask(e), buttons: e.buttons & 7, ...coord });
    };
    target.addEventListener("wheel", wheel, { passive: false });
    return () => target.removeEventListener("wheel", wheel);
  }, [port, active, failed]);
  useEffect(() => {
    const node = canvas.current;
    if (!node || failed) return;
    const ctx = node.getContext("2d", { alpha: false });
    setLoadError(null);
    setDialog(undefined);
    setDocumentSequence(0);
    setStatus(undefined);
    delete node.dataset.frame;
    let live = true;
    let sequence = 0;
    let committed = false;
    let lastStatus: Status | undefined;
    function reportVisit() {
      // Wait for a successful document and its committed, validated origin.
      if (!committed || lastStatus?.loading || !lastStatus?.origin) return;
      committed = false;
      onVisit?.(lastStatus.origin);
    }
    const revoke = () => {
      live = false;
      visible.current = false;
      ctx?.clearRect(0, 0, node.width, node.height);
      setFailed(true);
      onRevoked?.();
      void port.close(true).catch(() => {});
    };
    if (!ctx) { revoke(); return; }
    const unsubscribe = port.subscribe((event) => {
      if (!live || !sameOwner(event.owner, port.owner)) return;
      if (event.sequence !== sequence + 1) { revoke(); return; }
      sequence = event.sequence;
      if (event.kind === "context") {
        present.current(event.menu);
      } else if (event.kind === "cursor") {
        if (visible.current && field.current) field.current.style.cursor = event.shape;
      } else if (event.kind === "dialog") {
        setDialog(event.dialog);
      } else if (event.kind === "address") {
        if (lastStatus && lastStatus.origin.replace(/\/$/, "") === event.origin) {
          lastStatus = { ...lastStatus, address: event.address };
          setStatus(lastStatus);
          onStatus?.(lastStatus);
        }
      } else if (event.kind === "newTab") {
        if (visible.current) newTab.current?.(event.address, event.background, event.document);
      } else if (event.kind === "media") {
        onMedia?.(event.media);
      } else if (event.kind === "tools") {
        onTools?.(event.tools);
      } else if (event.kind === "status") {
        if (event.status.loading && !lastStatus?.loading && field.current) field.current.style.cursor = "";
        lastStatus = event.status;
        setStatus(event.status);
        onStatus?.(event.status);
        reportVisit();
      } else if (event.kind === "navigation") {
        committed = event.outcome === null;
        setLoadError(event.outcome);
        reportVisit();
        if (event.outcome === null) setDocumentSequence((n) => n + 1);
      } else if (event.kind === "paint") {
        try {
          if (visible.current) {
            const rgba = pixels(event.width, event.height, event.bgra);
            if (node.width !== event.width) node.width = event.width;
            if (node.height !== event.height) node.height = event.height;
            ctx.putImageData(new ImageData(rgba, event.width, event.height), 0, 0);
            node.dataset.frame = String(event.frame);
          }
          port.acknowledge(event.frame);
        } catch { revoke(); }
      } else revoke();
    });
    return () => {
      live = false;
      unsubscribe();
      ctx.clearRect(0, 0, node.width, node.height);
    };
  }, [port, failed]);
  useLayoutEffect(() => {
    const node = canvas.current;
    if (node) {
      node.getContext("2d")?.clearRect(0, 0, node.width, node.height);
      delete node.dataset.frame;
    }
    if (field.current) field.current.style.cursor = "";
    setQuery("");
  }, [source, active, port]);
  useLayoutEffect(() => {
    const node = canvas.current;
    const target = field.current;
    if (!node || !target || failed) return;
    // Dialog cleanup can restore focus during a React commit, when React
    // suppresses delegated events. CEF and its supervisor must see the DOM
    // transition before any subsequent key or IME command.
    let focused = false;
    const focus = () => {
      if (focused || !visible.current) return;
      focused = true;
      if (!source) port.preedit?.(target);
      port.send({ kind: "focus", focused: true });
    };
    const blur = () => {
      pressed.current.clear();
      composing.current = false;
      pendingCommit.current = lastComposition.current = null;
      if (focused && !source) port.preedit?.(null);
      delete target.dataset.composing;
      target.value = "";
      if (focused && visible.current) port.send({ kind: "focus", focused: false });
      focused = false;
    };
    target.addEventListener("focus", focus);
    target.addEventListener("blur", blur);
    const refresh = () => {
      const { width, height } = node.getBoundingClientRect();
      const scale = Math.min(window.devicePixelRatio || 1, 4096 / Math.max(width, height, 1));
      visible.current = active && !document.hidden && width >= 1 && height >= 1;
      if (!visible.current) {
        target.style.cursor = "";
        blur();
      }
      port.visible(visible.current, Math.max(1, Math.floor(width * scale)), Math.max(1, Math.floor(height * scale)), source);
      if (target.ownerDocument.activeElement === target) focus();
    };
    const resize = new ResizeObserver(refresh);
    resize.observe(node);
    window.addEventListener("resize", refresh);
    document.addEventListener("visibilitychange", refresh);
    refresh();
    if (source && active) field.current?.focus();
    return () => {
      target.removeEventListener("focus", focus);
      target.removeEventListener("blur", blur);
      visible.current = false;
      blur();
      resize.disconnect();
      window.removeEventListener("resize", refresh);
      document.removeEventListener("visibilitychange", refresh);
      port.visible(false, 1, 1);
    };
  }, [active, port, failed, source]);
  useEffect(() => {
    if (active && source && sourceReady && !finding && document.activeElement === document.body) {
      field.current?.focus();
    }
  }, [active, source, sourceReady, finding]);
  function point(e: { clientX: number; clientY: number }) {
    const node = canvas.current;
    if (!node || !visible.current || !active || failed) return;
    const box = node.getBoundingClientRect();
    if (!box.width || !box.height) return;
    return {
      x: Math.max(0, Math.min(node.width - 1, Math.floor((e.clientX - box.left) * node.width / box.width))),
      y: Math.max(0, Math.min(node.height - 1, Math.floor((e.clientY - box.top) * node.height / box.height))),
    };
  }
  function contextMenu(pointer?: { clientX: number; clientY: number }) {
    const node = canvas.current;
    if (!node || !visible.current || !active || !tools || !dispatch ||
        composing.current || (!tools.devTools && !tools.source)) return;
    const box = node.getBoundingClientRect();
    const coord = pointer && point(pointer);
    const inside = pointer && pointer.clientX >= box.left && pointer.clientX < box.right &&
      pointer.clientY >= box.top && pointer.clientY < box.bottom;
    const hit = inside && coord ? port.hit?.(coord.x, coord.y, Number(node.dataset.frame)) : undefined;
    setContext({ left: pointer?.clientX ?? box.left + 12, top: pointer?.clientY ?? box.top + 12,
      hit, target: tools });
  }
  present.current = (menu) => {
    const node = canvas.current;
    if (!node || !active || !visible.current || !tools || !dispatch || source || composing.current ||
        menu.document !== tools.document || menu.x >= node.width || menu.y >= node.height) return;
    const box = node.getBoundingClientRect();
    const hit = port.hit?.(menu.x, menu.y, Number(node.dataset.frame));
    setContext({ menu, target: tools, hit, left: box.left + menu.x * box.width / node.width,
      top: box.top + menu.y * box.height / node.height });
  };
  function edit(menu: MenuRequest, action: MenuAction | "copyLink") {
    setContext(undefined);
    if (!active || !visible.current || source || menu.document !== tools?.document ||
        menu !== context?.menu || !field.current) return;
    field.current.focus();
    if (action === "copyLink") {
      if (menu.link) void copyPageLink(field.current.ownerDocument, menu.link).catch(() => setCopyFailed(true));
    } else {
      port.send({ kind: "menuAction", token: menu.token, document: menu.document, action });
    }
  }
  function pointer(e: React.PointerEvent<HTMLTextAreaElement>, action: "down" | "up" | "move") {
    const coord = point(e);
    if (!coord) return;
    if (e.button > 2) {
      if (!source && (e.button === 3 || e.button === 4)) {
        e.preventDefault();
        if (action === "up") port.command(e.button === 3 ? "back" : "forward");
      }
      return;
    }
    if (action === "down") {
      setCopyFailed(false);
      e.currentTarget.focus();
      if (isMac() && e.button === 0 && e.ctrlKey) {
        e.preventDefault();
        secondary.current = e.pointerId;
        if (!tools?.transport || source) contextMenu(e);
      }
      e.currentTarget.setPointerCapture?.(e.pointerId);
    }
    const secondaryClick = secondary.current === e.pointerId;
    const button = secondaryClick ? 2 : Math.max(0, e.button);
    const buttons = secondaryClick && (e.buttons & 1) ? (e.buttons & 6) | 2 : e.buttons & 7;
    const count = clicks.current.count(action, button, e.timeStamp, e.clientX, e.clientY);
    if (action === "up") secondary.current = null;
    port.send({ kind: "pointer", action, button, clicks: count, buttons,
      modifiers: secondaryClick ? keyMask(e) & ~2 : keyMask(e), ...coord });
  }
  function key(e: React.KeyboardEvent<HTMLTextAreaElement>, down: boolean) {
    if (!active || !visible.current || composing.current || e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (!e.altKey && !e.ctrlKey && !e.metaKey &&
        (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) &&
        tools && (tools.devTools || tools.source)) {
      e.preventDefault();
      e.stopPropagation();
      if (down && !e.repeat) contextMenu();
      return;
    }
    if ((e.ctrlKey || e.metaKey) && ["l", "t", "w", "f"].includes(e.key.toLowerCase())) return;
    if (e.key === "Tab" && (source || e.ctrlKey || e.metaKey || e.altKey)) return;
    const modifiers = keyMask(e);
    if (e.key.length > 1 || e.metaKey || e.ctrlKey) e.preventDefault();
    e.stopPropagation();
    if (!Number.isInteger(e.keyCode) || e.keyCode < 1 || e.keyCode > 255) return;
    // Enter/Escape can dismiss a host dialog on keydown and release over
    // the page. Only forward releases paired in this same focus interval.
    const physical = e.code || String(e.keyCode);
    if (down) pressed.current.add(physical);
    else if (!pressed.current.delete(physical)) return;
    port.send({ kind: "key", code: e.code || "", keyCode: e.keyCode, down, modifiers });
  }
  if (failed) return <p hidden={!active} role="alert">{t("Page closed. Reopen it explicitly.", "页面已关闭，请手动重新打开。")}</p>;
  return <section hidden={!active} className="tb-surface" aria-busy={status?.loading}
    data-testid={active ? "bv2-surface" : undefined}
    data-page-mount={mount} data-transport={tools?.transport}
    data-sandbox={tools ? tools.sandboxVerified ? "enabled" : "unknown" : undefined}
    data-devtools={tools?.devTools ? (tools.pending ? "pending" : tools.open ? "open" : "closed") : undefined}
    data-document-sequence={documentSequence} data-page-origin={status?.origin}>
    {!source && loadError && <p role="alert" data-navigation-error={loadError} style={{ userSelect: "text" }}>
      {loadError === "certificate"
        ? t("The certificate could not be verified. Check the address.", "无法验证网站证书，请检查地址。")
        : loadError === "proxy"
          ? t("The proxy connection failed. Check your proxy settings.", "代理连接失败，请检查代理设置。")
          : t("The page could not load. Check your connection and try again.", "网页加载失败，请检查网络连接后重试。")}
    </p>}
    {active && finding && <div className="tb-find">
      <Search size={14} aria-hidden="true" />
      <input ref={search} data-testid="bv2-find-query" type="search" aria-label={t("Find in page", "页内查找")} maxLength={1024} value={query}
        autoComplete="off" spellCheck={false} onChange={(e) => setQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === "Enter" && query) port.command(e.shiftKey ? "findPrevious" : "find", query);
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            if (query) { setQuery(""); port.command("endFind"); }
            else dismissFind();
          }
        }} />
      <IconButton label={t("Close find", "关闭查找")} onClick={dismissFind}><X size={14} /></IconButton>
    </div>}
    <div className="tb-frame" data-source-hidden={!!source && !sourceReady}>
      <canvas ref={canvas} aria-hidden="true" />
      <textarea ref={field} readOnly={!!source} data-testid={active ? "bv2-page-input" : undefined}
        aria-label={source ? t("Read-only page source", "只读网页源代码") : t("Page input", "网页输入")} spellCheck={false} autoComplete="off"
        onDrop={(e) => e.preventDefault()} onPaste={(e) => e.preventDefault()} onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
          if ((!tools?.transport || source) && secondary.current === null) contextMenu(e.button === 2 ? e : undefined);
        }}
        onPointerDown={(e) => pointer(e, "down")} onPointerUp={(e) => pointer(e, "up")}
        onPointerMove={(e) => pointer(e, "move")}
        onPointerCancel={(e) => { pointer(e, "up"); clicks.current.reset(); secondary.current = null; }}
        onKeyDown={(e) => { pendingCommit.current = lastComposition.current = null; key(e, true); }}
        onKeyUp={(e) => key(e, false)}
        onCompositionStart={(e) => {
          pendingCommit.current = null;
          composing.current = true;
          e.currentTarget.dataset.composing = "true";
        }}
        onCompositionUpdate={(e) => {
          if (composing.current && visible.current) port.send({ kind: "ime", text: e.data, commit: false });
        }}
        onCompositionEnd={(e) => {
          const field = e.currentTarget;
          const confirmed = e.isTrusted && pendingCommit.current === e.data && field.value === e.data &&
            field.ownerDocument.activeElement === field && !field.readOnly;
          pendingCommit.current = null;
          if ((composing.current || confirmed) && visible.current) {
            port.send({ kind: "ime", text: e.data, commit: true });
            lastComposition.current = e.data;
          }
          composing.current = false;
          delete e.currentTarget.dataset.composing;
          e.currentTarget.value = "";
        }}
        onInput={(e) => {
          const event = e.nativeEvent as InputEvent;
          // With inline preedit off, WebKitGTK can deliver only the final
          // insertFromComposition + compositionend pair. Don't accept a lone
          // end, reuse a previous focus interval, or commit the pair twice.
          const field = e.currentTarget;
          pendingCommit.current = !composing.current && visible.current && event.isTrusted &&
            event.isComposing && event.inputType === "insertFromComposition" && event.data &&
            field.ownerDocument.activeElement === field && !field.readOnly && field.value === event.data
            ? event.data : null;
          if (composing.current || event.isComposing) return;
          const duplicate = lastComposition.current === event.data;
          lastComposition.current = null;
          if (!duplicate && visible.current && event.inputType === "insertText" && event.data) {
            port.send({ kind: "ime", text: event.data, commit: true });
          }
          e.currentTarget.value = "";
        }} />
    </div>
    {active && !source && dialog && port.dialog && <WebDialogPrompt key={dialog.request} dialog={dialog}
      t={t} reply={port.dialog} returnFocus={field.current} />}
    {active && copyFailed && <p role="alert">{t("Could not copy the link.", "无法复制链接。")}</p>}
    {active && context && dispatch && <PageContextMenu location={context} edit={edit} input={field} dispatch={dispatch}
      t={t} dismiss={() => setContext(undefined)} />}
  </section>;
}
