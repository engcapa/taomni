import { useCallback, useEffect, useRef, useState } from "react";
import {
  ApiError,
  encoded,
  errorText,
  request,
  type DesktopWindowsResponse,
  type Instance,
  type ScreenCapture,
  type WindowInputResponse,
} from "./api";
import {
  isDesktopWindows,
  isScreenCapture,
  isWindowInputResponse,
} from "./apiContracts";
import { refreshTargets, type TargetList } from "./windowTargets";

const QUICK_KEYS = [
  { id: "enter", label: "Enter" },
  { id: "tab", label: "Tab" },
  { id: "escape", label: "Esc" },
  { id: "backspace", label: "⌫" },
  { id: "f5", label: "F5" },
  { id: "ctrl-l", label: "Ctrl+L" },
  { id: "ctrl-c", label: "Ctrl+C" },
  { id: "ctrl-a", label: "Ctrl+A" },
  { id: "ctrl-enter", label: "Ctrl+Enter" },
] as const;

interface DesktopProps {
  instance: Instance;
  initialScreenEnabled?: boolean;
}

export function DesktopView(props: DesktopProps) {
  const { id, deviceId, endpoint } = props.instance;
  return <DesktopControls key={JSON.stringify([id, deviceId, endpoint])} {...props} />;
}

function DesktopControls({ instance, initialScreenEnabled = false }: DesktopProps) {
  const [screen, setScreen] = useState<ScreenCapture | null>(null);
  const [screenEnabled, setScreenEnabled] = useState(initialScreenEnabled);
  const [screenLoading, setScreenLoading] = useState(false);
  const [screenDisabled, setScreenDisabled] = useState(false);
  const [screenError, setScreenError] = useState("");
  const [displayId, setDisplayId] = useState("");
  const [autoRefresh, setAutoRefresh] = useState(false);

  const [{ windows, selected: activeWindow }, setTargets] = useState<TargetList>({ windows: [] });
  const selectedWindowId = activeWindow?.id ?? "";
  function selectWindow(id: string) {
    setTargets(list => ({ windows: list.windows, selected: list.windows.find(item => item.id === id) ?? null }));
    setInputResult("");
    setInputError("");
  }
  const [windowsLoading, setWindowsLoading] = useState(false);
  const [windowsError, setWindowsError] = useState("");

  const [windowText, setWindowText] = useState("");
  const [submitWithEnter, setSubmitWithEnter] = useState(true);
  const [sendingInput, setSendingInput] = useState(false);
  const [inputResult, setInputResult] = useState("");
  const [inputError, setInputError] = useState("");

  const inputAbort = useRef<AbortController | null>(null);
  const screenGen = useRef(0);
  const screenAbort = useRef<AbortController | null>(null);
  const windowsGen = useRef(0);
  const windowsAbort = useRef<AbortController | null>(null);
  const displayIdRef = useRef(displayId);
  displayIdRef.current = displayId;

  const refreshScreen = useCallback(async (overrideDisplay?: string) => {
    const gen = ++screenGen.current;
    screenAbort.current?.abort();
    const controller = new AbortController();
    screenAbort.current = controller;
    setScreenLoading(true);
    const chosen = overrideDisplay ?? displayIdRef.current;
    const query = chosen ? `?display=${encoded(chosen)}` : "";
    try {
      const value = await request<ScreenCapture>(instance, `/desktop/screen${query}`, undefined, controller.signal);
      if (gen !== screenGen.current) return;
      if (!isScreenCapture(value)) throw new ApiError("invalid_api_response");
      setScreen(value);
      setScreenEnabled(true);
      setScreenDisabled(false);
      setScreenError("");
      if (!displayIdRef.current && value.display_id) setDisplayId(value.display_id);
    } catch (error) {
      if (gen !== screenGen.current || (error instanceof DOMException && error.name === "AbortError")) return;
      if (error instanceof ApiError && error.code === "screen_capture_disabled") {
        setScreen(null);
        setScreenEnabled(false);
        setScreenDisabled(true);
        setAutoRefresh(false);
        setScreenError("");
      } else {
        setScreenError(errorText(error));
      }
    } finally {
      if (gen === screenGen.current) setScreenLoading(false);
    }
  }, [instance]);

  const refreshWindows = useCallback(async () => {
    const gen = ++windowsGen.current;
    windowsAbort.current?.abort();
    const controller = new AbortController();
    windowsAbort.current = controller;
    setWindowsLoading(true);
    try {
      const value = await request<DesktopWindowsResponse>(instance, "/desktop/windows", undefined, controller.signal);
      if (gen !== windowsGen.current) return;
      if (!isDesktopWindows(value)) throw new ApiError("invalid_api_response");
      setTargets(current => refreshTargets(value.windows, current.selected));
      setScreenEnabled(value.screen_capture_enabled);
      setWindowsError("");
    } catch (error) {
      if (gen !== windowsGen.current || (error instanceof DOMException && error.name === "AbortError")) return;
      setWindowsError(errorText(error));
    } finally {
      if (gen === windowsGen.current) setWindowsLoading(false);
    }
  }, [instance]);

  useEffect(() => {
    void refreshScreen();
    void refreshWindows();
    return () => {
      ++screenGen.current;
      ++windowsGen.current;
      screenAbort.current?.abort();
      windowsAbort.current?.abort();
    };
  }, [refreshScreen, refreshWindows]);

  useEffect(() => () => inputAbort.current?.abort(), []);

  useEffect(() => {
    if (!autoRefresh || screenDisabled) return;
    const timer = setInterval(() => {
      if (!screenLoading) void refreshScreen();
    }, 2000);
    return () => clearInterval(timer);
  }, [autoRefresh, screenDisabled, screenLoading, refreshScreen]);

  const deliverWindowInput = async (payload: { text: string; key?: string; submit: boolean }, clearText = false) => {
    if (!activeWindow || windowsLoading || windowsError || sendingInput) {
      setInputError("请先选择目标窗口。");
      return;
    }
    if (inputAbort.current) return;
    const controller = new AbortController();
    inputAbort.current = controller;
    setSendingInput(true);
    setInputError("");
    setInputResult("");
    try {
      const value = await request<WindowInputResponse>(
        instance,
        `/desktop/windows/${encoded(selectedWindowId)}/input`,
        payload,
        controller.signal,
      );
      if (controller.signal.aborted) return;
      if (!isWindowInputResponse(value) || value.window_id !== selectedWindowId) {
        throw new ApiError("invalid_api_response");
      }
      if (clearText) setWindowText(current => current === payload.text ? "" : current);
      const desc = payload.key
        ? `已发送按键 ${payload.key}`
        : `已发送文本（${payload.text.length} 字符${payload.submit ? " + Enter" : ""}）`;
      setInputResult(`${desc} 到窗口“${value.title || value.window_id}”。`);
      if (screenEnabled) void refreshScreen();
    } catch (error) {
      if (!controller.signal.aborted) setInputError(errorText(error));
    } finally {
      inputAbort.current = null;
      if (!controller.signal.aborted) setSendingInput(false);
    }
  };

  const onSubmitWindowInput = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!windowText && !submitWithEnter) {
      setInputError(errorText(new ApiError("empty_window_input")));
      return;
    }
    await deliverWindowInput({ text: windowText, submit: submitWithEnter }, true);
  };

  const inputDisabled = sendingInput || windowsLoading || !!windowsError || !activeWindow;
  const displays = screen?.displays ?? [];

  return <div data-testid="mobile-desktop-view">
    <div className="page-title">
      <p className="eyebrow">DESKTOP REMOTE</p>
      <h1>桌面屏幕与窗口控制</h1>
      <p className="muted">查看服务器当前桌面屏幕，或向指定窗口发送文字和按键。</p>
    </div>

    <section className="card" data-testid="mobile-desktop-screen-card">
      <div className="section-heading">
        <h2>桌面屏幕</h2>
        <div className="heading-actions">
          {displays.length > 1 && <select
            aria-label="选择显示器"
            data-testid="mobile-desktop-display"
            value={displayId}
            onChange={e => { const next = e.target.value; setDisplayId(next); void refreshScreen(next); }}
          >
            {displays.map(d => <option key={d.id} value={d.id}>{d.name} ({d.width}×{d.height}){d.primary ? " · 主屏" : ""}</option>)}
          </select>}
          {screenEnabled && !screenDisabled && <button
            type="button"
            data-testid="mobile-desktop-auto-refresh"
            aria-pressed={autoRefresh}
            onClick={() => setAutoRefresh(v => !v)}
          >{autoRefresh ? "自动刷新: 开" : "自动刷新"}</button>}
          <button
            type="button"
            className="primary"
            data-testid="mobile-desktop-refresh"
            disabled={screenLoading}
            onClick={() => void refreshScreen()}
          >{screenLoading ? "刷新中…" : "刷新屏幕"}</button>
        </div>
      </div>

      {screenDisabled ? (
        <p className="security-note" data-testid="mobile-screen-disabled">
          当前未开启“允许在手机 Web 和飞书查看当前屏幕”。请在 Taomni 桌面端 设置 → 移动服务 中开启后，再点击“刷新屏幕”。
        </p>
      ) : screenError ? (
        <p className="error" role="alert" data-testid="mobile-screen-error">{screenError}</p>
      ) : screen ? (
        <>
          <img
            className="desktop-screen-img"
            data-testid="mobile-screen-image"
            alt={`桌面屏幕 ${screen.display_name || screen.display_id}`}
            src={`data:${screen.mime};base64,${screen.image_b64}`}
          />
          <p className="note" data-testid="mobile-screen-meta">
            显示器：{screen.display_name || screen.display_id} · 画面 {screen.width}×{screen.height}（物理 {screen.screen_width}×{screen.screen_height}）
          </p>
        </>
      ) : (
        <p className="muted" data-testid="mobile-screen-loading">
          {screenLoading ? "正在获取当前桌面屏幕…" : "点击“刷新屏幕”查看当前桌面画面。"}
        </p>
      )}
    </section>

    <section className="card" data-testid="mobile-windows-card">
      <div className="section-heading">
        <h2>指定窗口输入</h2>
        <div className="heading-actions">
          <button
            type="button"
            data-testid="mobile-windows-refresh"
            disabled={windowsLoading || sendingInput}
            onClick={() => void refreshWindows()}
          >{windowsLoading ? "刷新中…" : "刷新窗口"}</button>
        </div>
      </div>

      {windowsError && <p className="error" role="alert" data-testid="mobile-windows-error">{windowsError}</p>}

      {windows.length > 0 ? <>
        <label>
          目标窗口（{windows.length} 个可用）
          <select
            data-testid="mobile-window-select"
            value={selectedWindowId}
            disabled={sendingInput || windowsLoading}
            onChange={e => selectWindow(e.target.value)}
          >
            {!activeWindow && <option value="" disabled>请选择目标窗口</option>}
            {windows.map(win => <option key={win.id} value={win.id}>
              {win.title || "(无标题)"}{win.app_name ? ` — ${win.app_name}` : ""}{win.focused ? " [当前聚焦]" : ""}
            </option>)}
          </select>
        </label>
        <div className="window-chips">
          {windows.slice(0, 8).map(win => <button
            type="button"
            key={win.id}
            data-testid="mobile-window-item"
            data-window-id={win.id}
            aria-pressed={win.id === selectedWindowId}
            className="window-chip"
            disabled={sendingInput || windowsLoading}
            onClick={() => selectWindow(win.id)}
          >
            <strong>{win.title || "(无标题)"}</strong>
            <small>{win.app_name || win.kind}{win.focused ? " · 聚焦" : ""}{win.minimized ? " · 最小化" : ""}</small>
          </button>)}
        </div>
      </> : !windowsLoading && !windowsError ? (
        <p className="muted" data-testid="mobile-windows-empty">未检测到可用桌面窗口，请先刷新或打开应用窗口。</p>
      ) : null}

      <form onSubmit={e => void onSubmitWindowInput(e)}>
        <label>
          {activeWindow ? `发送到：${activeWindow.title || activeWindow.id}` : "发送输入文本"}
          <textarea
            data-testid="mobile-window-input"
            placeholder="输入要发送到所选窗口的文本…"
            value={windowText}
            onChange={e => setWindowText(e.target.value)}
          />
        </label>
        <div className="actions">
          <label className="inline-check">
            <input
              type="checkbox"
              data-testid="mobile-window-submit"
              checked={submitWithEnter}
              onChange={e => setSubmitWithEnter(e.target.checked)}
            />
            发送后附带回车 (Enter)
          </label>
          <button
            type="submit"
            className="primary"
            data-testid="mobile-window-send"
            disabled={inputDisabled}
          >{sendingInput ? "发送中…" : "发送输入"}</button>
        </div>
      </form>

      <div className="keys" aria-label="快捷窗口按键">
        {QUICK_KEYS.map(item => <button
          type="button"
          key={item.id}
          data-testid={`mobile-window-key-${item.id}`}
          disabled={inputDisabled}
          onClick={() => void deliverWindowInput({ text: "", key: item.id, submit: false })}
        >{item.label}</button>)}
      </div>

      {inputResult && <p className="note" data-testid="mobile-window-result">{inputResult}</p>}
      {inputError && <p className="error" role="alert" data-testid="mobile-window-error">{inputError}</p>}
    </section>
  </div>;
}
