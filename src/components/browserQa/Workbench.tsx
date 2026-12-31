import { useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { ArrowLeft, ArrowRight, ArrowRightToLine, EyeOff, Plus, RotateCw, Square, X } from "lucide-react";
import { useLocale } from "../../lib/i18n";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { SectionTabs, sectionTab } from "../ui/SectionTabs";
import { destination, height, pages, pairing, SurfaceChannel, width, type Snapshot } from "./channel";
import { Surface } from "./Surface";

const copy = {
  en: {
    name: "Offline browser", pair: "One-time pairing code", connect: "Connect", exit: "Return to Home",
    privateTab: "New private tab", private: "Private", checking: "Checking storage…",
    error: "Session unavailable. Request a new pairing code from the isolated QA controller.",
    invalid: "Use the port and single-use code provided by the QA controller.",
    offline: "Offline documents only. Enter notes or reading.", notes: "Notebook", reading: "Reading",
    address: "Document address", open: "Open document", add: "New tab", close: "Close tab",
    previous: "Go back", next: "Go forward", reload: "Reload", stop: "Stop loading",
    loading: "Loading…", surface: "Page content. Press Tab to leave the page.",
    limit: "Tab limit reached. Close a tab or start a new session.", empty: "Open a tab to begin.",
  },
  "zh-CN": {
    name: "离线浏览器", pair: "一次性配对码", connect: "连接", exit: "返回首页",
    privateTab: "新建无痕标签页", private: "无痕", checking: "正在检查存储隔离…",
    error: "连接不可用。请从隔离验证控制端获取新的配对码。", invalid: "请输入验证控制端提供的端口和一次性配对码。",
    offline: "仅限离线文档。请输入 notes 或 reading。", notes: "笔记", reading: "阅读",
    address: "文档地址", open: "打开文档", add: "新建标签页", close: "关闭标签页",
    previous: "后退", next: "前进", reload: "重新加载", stop: "停止加载",
    loading: "正在加载…", surface: "网页内容。按 Tab 离开页面。", limit: "已达标签上限，请关闭标签或开始新会话。",
    empty: "新建标签页以开始浏览。",
  },
};
const initial: Snapshot = { tabs: [], active: 0, canAdd: false };
const icon = "taomni-btn size-7 shrink-0";
const field = "taomni-input min-w-0 flex-1 aria-invalid:border-[var(--taomni-danger-border)]";

export default function Workbench({ active, leave }: { active: boolean; leave: () => void }) {
  const t = copy[useLocale().locale];
  const canvas = useRef<HTMLCanvasElement>(null);
  const address = useRef<HTMLInputElement>(null);
  const socket = useRef<WebSocket | null>(null);
  const channel = useRef<SurfaceChannel | null>(null);
  const timer = useRef(0);
  const [snapshot, update] = useState(initial);
  const [phase, setPhase] = useState<"pair" | "connecting" | "ready" | "error">("pair");
  const [draft, setDraft] = useState<string | null>(null);
  const [invalid, setInvalid] = useState(false);
  const { tabs, active: id } = snapshot;
  const current = tabs.find(tab => tab.id === id);
  const page = current?.page ?? 0;
  const loading = !!(current && current.flags & 4);
  const busy = phase === "connecting";
  const ready = phase === "ready";

  useEffect(() => {
    setDraft(null);
    setInvalid(false);
  }, [id]);

  useEffect(() => {
    const visible = () => channel.current?.visible(active && !document.hidden);
    visible();
    document.addEventListener("visibilitychange", visible);
    return () => document.removeEventListener("visibilitychange", visible);
  }, [active, ready, id]);

  function disconnect() {
    const ws = socket.current;
    socket.current = null;
    channel.current = null;
    window.clearTimeout(timer.current);
    if (ws?.readyState === WebSocket.OPEN) ws.send("close");
    ws?.close();
  }

  useEffect(() => disconnect, []);

  function connect(value: string) {
    const pair = pairing(value);
    if (!pair) {
      setInvalid(true);
      return;
    }
    if (socket.current) return;
    setInvalid(false);
    setPhase("connecting");
    update(initial);
    let ws: WebSocket;
    try {
      ws = new WebSocket("ws://127.0.0.1:" + pair.port + "/");
    } catch {
      setPhase("error");
      return;
    }
    socket.current = ws;
    ws.binaryType = "arraybuffer";
    function failure() {
      if (socket.current !== ws) return;
      disconnect();
      update(initial);
      setPhase("error");
    }
    timer.current = window.setTimeout(failure, 30000);
    const owner = new SurfaceChannel(packet => {
      if (socket.current !== ws || ws.readyState !== WebSocket.OPEN || ws.bufferedAmount > 16384) {
        failure();
        return;
      }
      ws.send(packet);
    }, pixels => {
      const context = canvas.current?.getContext("2d", { alpha: false });
      if (!context) return;
      if (pixels) context.putImageData(new ImageData(new Uint8ClampedArray(pixels.buffer as ArrayBuffer,
        pixels.byteOffset, pixels.byteLength), width, height), 0, 0);
      else context.clearRect(0, 0, width, height);
    }, update);
    channel.current = owner;
    ws.onopen = () => {
      if (socket.current === ws) ws.send(pair.token);
      pair.token = "";
    };
    ws.onerror = ws.onclose = failure;
    ws.onmessage = event => {
      if (socket.current !== ws) return;
      try {
        if (event.data === "ready") {
          window.clearTimeout(timer.current);
          // The first CEF frame can immediately follow the ready message.
          // Mount the canvas before accepting any frame acknowledgements.
          flushSync(() => {
            owner.receive(event.data);
            setPhase("ready");
          });
        } else if (typeof event.data === "string" && event.data.startsWith("isolated ")) {
          flushSync(() => owner.receive(event.data));
        } else owner.receive(event.data);
      } catch {
        failure();
      }
    };
  }

  function navigate() {
    const target = destination(draft ?? pages[page]);
    if (target < 1) {
      setInvalid(true);
      return;
    }
    channel.current?.input(id, "G", target);
    setInvalid(false);
    setDraft(null);
  }

  function exit() {
    disconnect();
    leave();
    requestAnimationFrame(() => document.querySelector<HTMLButtonElement>('[data-testid="cef-qa-open"]')?.focus());
  }

  return <section aria-label={t.name} data-testid="cef-qa-workbench"
    className="flex flex-col h-full min-w-0 gap-2 p-3 overflow-auto bg-[var(--taomni-panel-bg)] text-[var(--taomni-text)]"
    onKeyDown={event => {
      if (!ready || event.defaultPrevented || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229
        || event.altKey || event.shiftKey || (!event.ctrlKey && !event.metaKey)) return;
      const key = event.key.toLowerCase();
      if (key === "l" && id) address.current?.focus();
      else if (key === "w" && id) channel.current?.close(id);
      else if (key === "t") channel.current?.open();
      else if (key === "tab" && event.ctrlKey && tabs.length > 1) {
        const index = tabs.findIndex(tab => tab.id === id);
        channel.current?.select(tabs[(index + 1) % tabs.length].id);
      } else return;
      event.preventDefault();
      event.stopPropagation();
    }}>
    <div className="flex items-center gap-2">
      <Button variant="ghost" data-testid="cef-qa-exit" onClick={exit}>{t.exit}</Button>
      <strong>{t.name}</strong>
    </div>
    {!ready ? <form className="flex flex-wrap gap-2 items-center max-w-xl" onSubmit={event => {
      event.preventDefault();
      const node = event.currentTarget.elements.namedItem("pair") as HTMLInputElement;
      const value = node.value;
      node.value = "";
      connect(value);
    }}>
      <label htmlFor="cef-qa-code">{t.pair}</label>
      <input id="cef-qa-code" data-testid="cef-qa-code" name="pair" type="password" className={field}
        autoComplete="off" maxLength={70} disabled={busy} aria-invalid={invalid}
        aria-describedby={invalid ? "cef-qa-invalid" : undefined} onChange={() => setInvalid(false)} />
      <Button type="submit" variant="primary" busy={busy}>{t.connect}</Button>
      {invalid && <p id="cef-qa-invalid" role="alert">{t.invalid}</p>}
      {phase === "error" && <p role="alert">{t.error}</p>}
    </form> : <>
      <div className="flex items-center gap-1">
        <SectionTabs aria-label={t.name} className="flex min-w-0 overflow-x-auto">
          {tabs.map(tab => <Button key={tab.id} id={"cef-tab-" + tab.id} {...sectionTab(tab.id === id)}
            data-storage={tab.storage ?? "default"}
            aria-controls="cef-view" className="taomni-section-tab shrink-0"
            onAuxClick={event => { if (event.button === 1) channel.current?.close(tab.id); }}
            onClick={() => channel.current?.select(tab.id)}>
            {tab.storage === "private" && <><EyeOff size={14} />{t.private} </>}
            {tab.storage === "pending" ? t.checking : tab.page === 2 ? t.reading : tab.page ? t.notes : t.loading} {tab.id}
          </Button>)}
        </SectionTabs>
        <IconButton data-testid="cef-qa-add" label={t.add} className={icon} data-variant="ghost" disabled={!snapshot.canAdd}
          onClick={() => channel.current?.open()}><Plus size={14} /></IconButton>
        <IconButton data-testid="cef-qa-private" label={t.privateTab} className={icon} data-variant="ghost" disabled={!snapshot.canAdd}
          onClick={() => channel.current?.open(true)}><EyeOff size={14} /></IconButton>
        {id > 0 && <IconButton data-testid="cef-qa-close" label={t.close} className={icon} data-variant="ghost"
          onClick={() => channel.current?.close(id)}><X size={14} /></IconButton>}
      </div>
      {!snapshot.canAdd && <p role="status">{t.limit}</p>}
      {current?.storage === "pending" ? <p id="cef-view" role="status">{t.checking}</p>
        : current && channel.current ? <div role="tabpanel" id="cef-view" aria-labelledby={"cef-tab-" + id}>
        <div className="flex items-center gap-1">
          <IconButton label={t.previous} className={icon} data-variant="ghost" disabled={!(current.flags & 1)}
            onClick={() => channel.current?.input(id, "B")}><ArrowLeft size={14} /></IconButton>
          <IconButton label={t.next} className={icon} data-variant="ghost" disabled={!(current.flags & 2)}
            onClick={() => channel.current?.input(id, "F")}><ArrowRight size={14} /></IconButton>
          <IconButton label={loading ? t.stop : t.reload} className={icon} data-variant="ghost"
            onClick={() => channel.current?.input(id, loading ? "S" : "R")}>
            {loading ? <Square size={14} /> : <RotateCw size={14} />}
          </IconButton>
          <input ref={address} className={field} aria-label={t.address} data-testid="cef-qa-address"
            value={draft ?? pages[page]} autoComplete="off" spellCheck={false} maxLength={64}
            aria-invalid={invalid} aria-describedby="cef-address-help"
            onChange={event => { setDraft(event.target.value); setInvalid(false); }}
            onKeyDown={event => {
              if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
              if (event.key === "Enter") navigate();
              else if (event.key === "Escape") { setDraft(null); setInvalid(false); }
              else return;
              event.preventDefault();
              event.stopPropagation();
            }} />
          <IconButton className={icon} label={t.open} onClick={navigate}><ArrowRightToLine size={14} /></IconButton>
        </div>
        <p id="cef-address-help" className={invalid ? "text-[var(--taomni-danger-text)] my-2" : "my-2"}
          role={invalid ? "alert" : "status"}>{loading ? t.loading : t.offline}</p>
        <Surface key={id} id={id} channel={channel.current} canvas={canvas} label={t.surface} />
      </div> : <p role="status">{t.empty}</p>}
    </>}
  </section>;
}
