import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { ConfirmDialog } from "../../../crates/taomni-plugin-api/frontend/ui/ConfirmDialog";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { SectionTabs, sectionTab } from "../../../crates/taomni-plugin-api/frontend/ui/SectionTabs";
import type { Api, Panel, Preview, Destination } from "./control";
import { pagePort } from "./channel";
import { PageSurface, type PagePort } from "./PageSurface";

type Failure = "admission" | "pairing" | "startup";
type Tab = { port?: PagePort; id: number; draft: string; preview?: Preview; error?: boolean | Failure; ephemeral?: boolean };

function failureStage(error: unknown): Failure | true {
  if (!(error instanceof Error)) return true;
  switch (error.name) {
    case "BrowserAdmissionError": return "admission";
    case "BrowserPairingError": return "pairing";
    case "BrowserStartupError": return "startup";
    default: return true;
  }
}

export function Workbench({ api, active, t, identity, state, save, busy, destination, consumed }: Panel & {
  api: Api; active: boolean; destination?: Destination; consumed: (failed: boolean) => void;
}) {
  const [tabs, setTabs] = useState<Tab[]>([{ id: 0, draft: "" }]);
  const [selected, select] = useState(0);
  const [privateRevision, setPrivateRevision] = useState<number>();
  useEffect(() => { setPrivateRevision(undefined); }, [active, state.revision]);
  const [resolving, setResolving] = useState(false);
  const sequence = useRef(0);
  const workspace = useId();
  const pages = useRef(new Map<number, PagePort>());
  const closing = useRef(new Set<number>());
  const ready = state.engine === "ready" && !!api.openPage && identity.enabled;
  useEffect(() => {
    const owned = pages.current;
    return () => {
      for (const page of owned.values()) void page.close(true).catch(() => {});
      owned.clear();
    };
  }, [api, ready]);
  useEffect(() => {
    setTabs((all) => all.map((tab) => tab.port && !pages.current.has(tab.id)
      ? { ...tab, port: undefined, preview: undefined, error: true } : tab));
  }, [api, ready]);
  const input = useRef<HTMLInputElement>(null);
  const pending = useRef<AbortController | null>(null);
  const latest = useRef({ tabs, selected, active });
  latest.current = { tabs, selected, active };
  const current = tabs.find((tab) => tab.id === selected)!;
  const preview = current.preview;
  const bookmarked = identity.bookmarks.some((item) => item.url === preview?.address);

  function cancel() {
    pending.current?.abort();
    pending.current = null;
    setResolving(false);
  }
  useEffect(() => {
    cancel();
    return () => pending.current?.abort();
  }, [active, api, state.revision, ready]);
  function patch(change: Partial<Tab>) {
    setTabs((all) => all.map((tab) => tab.id === selected ? { ...tab, ...change } : tab));
  }
  function switchTab(id: number, focus = false) {
    cancel();
    select(id);
    if (focus) input.current?.focus();
  }
  function add(ephemeral = false) {
    if (tabs.length >= 32) return;
    const id = ++sequence.current;
    setTabs([...tabs, { id, draft: "", ephemeral }]);
    switchTab(id, true);
  }
  const last = useRef<Destination | null>(null);
  useEffect(() => {
    if (!active || !destination || last.current === destination) return;
    last.current = destination;
    if (destination.revision !== state.revision || tabs.length >= 32) {
      consumed(true);
      return;
    }
    const id = ++sequence.current;
    setTabs((all) => [...all, { id, draft: destination.address }]);
    switchTab(id, true);
    consumed(false);
  }, [active, destination, state.revision]);
  async function close() {
    if (closing.current.has(selected)) return;
    cancel();
    const port = current.port;
    if (port) {
      closing.current.add(selected);
      try {
        if (!(await port.close(false)) || pages.current.get(selected) !== port) return;
        pages.current.delete(selected);
      } catch {
        if (pages.current.get(selected) === port) patch({ error: true });
        return;
      } finally {
        closing.current.delete(selected);
      }
    }
    const snapshot = latest.current;
    const index = snapshot.tabs.findIndex((tab) => tab.id === selected);
    if (index < 0) return;
    const rest = snapshot.tabs.filter((tab) => tab.id !== selected);
    const next = rest.length ? rest : [{ id: selected, draft: "" }];
    const id = snapshot.selected === selected ? next[Math.min(index, next.length - 1)].id : snapshot.selected;
    latest.current = { ...snapshot, tabs: next, selected: id };
    setTabs(next);
    select(id);
    if (snapshot.active && snapshot.selected === selected) input.current?.focus();
  }
  function key(event: KeyboardEvent) {
    if (!active || event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229
      || event.altKey || event.shiftKey || event.repeat) return;
    const mac = /Mac/.test(navigator.platform);
    if (mac ? !event.metaKey || event.ctrlKey : !event.ctrlKey || event.metaKey) return;
    const action = event.key.toLowerCase();
    if (!["l", "t", "w"].includes(action)) return;
    event.preventDefault();
    event.stopPropagation();
    if (action === "l") { input.current?.focus(); input.current?.select(); }
    else if (action === "t") add();
    else close();
  }

  async function resolve(value: string) {
    if (!active || !identity.enabled || !value.trim() || busy || closing.current.has(selected)) return;
    cancel();
    const controller = new AbortController();
    pending.current = controller;
    setResolving(true);
    patch({ draft: value, error: false, preview: undefined });
    try {
      const result = await api.invoke<Preview>("browser/resolve", {
        input: value, hostInstance: state.hostInstance, revision: state.revision,
        ...(current.ephemeral ? { ephemeral: true } : { identityId: identity.id }),
      }, { signal: controller.signal });
      if (controller.signal.aborted) return;
      if (result.identityId !== (current.ephemeral ? "private" : identity.id)) throw Error("stale");
      if (result.effective === "blocked") {
        patch({ preview: result, draft: result.address });
        return;
      }
      if (!ready || !api.openPage || !["direct", "proxy"].includes(result.effective)) throw Error("blocked");
      if (current.port) {
        await current.port.navigate(result.address, state.revision, controller.signal);
        if (!controller.signal.aborted) patch({ preview: result, draft: result.address });
        return;
      }
      const stream = await api.openPage({
        tabId: workspace + "/" + selected, hostInstance: state.hostInstance, revision: state.revision,
        identityId: result.identityId, address: result.address, ephemeral: !!current.ephemeral,
      }, controller.signal);
      const port = pagePort(stream);
      if (controller.signal.aborted || port.owner.hostInstance !== state.hostInstance
        || port.owner.identityId !== result.identityId || !port.owner.surfaceId || !port.owner.windowInstance
        || !port.owner.generation || port.owner.routeRevision !== state.revision) {
        await port.close(true);
        throw Error("stale");
      }
      pages.current.set(selected, port);
      patch({ preview: result, draft: result.address, port });
    } catch (error) {
      if (!controller.signal.aborted) patch({ error: failureStage(error) });
    } finally {
      if (pending.current === controller) cancel();
    }
  }

  return <section hidden={!active} onKeyDown={key} data-testid={active ? "bv2-workbench" : undefined}>
    {active && <>
    <div className="tb-row">
      <SectionTabs aria-label={t("Web pages", "网页标签")} className="tb-tabs">
        {tabs.map((tab) => <Button key={tab.id} {...sectionTab(tab.id === selected)}
          onClick={() => switchTab(tab.id)}>
          {tab.ephemeral && t("Private · ", "无痕 · ")}{tab.preview?.origin ?? t("New tab", "新标签页")} · {tab.id + 1}
        </Button>)}
      </SectionTabs>
      <Button disabled={tabs.length >= 32} onClick={() => add()} data-testid="bv2-new-tab">{t("New tab", "新标签页")}</Button>
      <Button disabled={tabs.length >= 32} onClick={() => {
        if (identity.preferences.network.mode === "direct") add(true);
        else setPrivateRevision(state.revision);
      }} data-testid="bv2-private">
        {t("Private tab · Direct", "无痕标签 · 直连")}
      </Button>
      <Button onClick={close}>{t("Close tab", "关闭标签")}</Button>
    </div>
    {privateRevision === state.revision && <ConfirmDialog title={t("Open a private tab?", "新建无痕标签？")}
      message={t("The new tab will connect directly. It will start blank without this identity’s proxy.",
        "新标签将使用直连，不继承当前身份的代理或网址。")}
      cancelLabel={t("Cancel", "取消")} confirmLabel={t("Open blank tab", "打开空白标签")}
      onCancel={() => setPrivateRevision(undefined)}
      onConfirm={() => { setPrivateRevision(undefined); add(true); }} />}
    <div className="tb-row">
      <input ref={input} aria-label={t("Address or search", "地址或搜索词")} data-testid="bv2-address"
        autoComplete="off" spellCheck={false} maxLength={8192} value={current.draft}
        disabled={!identity.enabled} placeholder={t("Enter an address or search terms", "输入网址或搜索词")}
        onChange={(event) => { cancel(); patch({ draft: event.target.value, preview: undefined, error: false }); }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          if (event.key === "Enter") { event.preventDefault(); void resolve(current.draft); }
          if (event.key === "Escape" && resolving) { event.stopPropagation(); cancel(); }
        }} />
      {resolving ? <Button onClick={cancel}>{t("Cancel", "取消")}</Button> :
        <Button variant="primary" disabled={!identity.enabled || !current.draft.trim()} data-testid="bv2-resolve"
          onClick={() => void resolve(current.draft)}>{ready ? t("Go", "访问") : t("Preview destination", "预览目标")}</Button>}
    </div>
    {current.error && <p role="alert" data-page-failure={current.error === true ? "other" : current.error}
      style={{ userSelect: "text" }}>
      {current.error === "admission"
        ? t("The page could not be authorized. Reload your settings and try again.", "页面未获授权，请重新读取设置后再试。")
        : current.error === "pairing"
          ? t("Could not connect to the local browser. Reopen this tab.", "无法连接本机浏览器，请重新打开标签页。")
          : current.error === "startup"
            ? t("The browser engine did not start. Close this tab and try again.", "浏览器引擎未能启动，请关闭标签页后重试。")
            : t("Check the address or reload your settings.", "请检查地址或重新读取设置。")}
    </p>}
    {preview && <div className="tb-row" data-testid="bv2-destination">
      <strong dir="ltr">{preview.origin}</strong>
      {!current.ephemeral && <Button onClick={() => void save(bookmarked ? { action: "unbookmark", url: preview.address }
        : { action: "bookmark", url: preview.address, title: preview.origin })}>
        {bookmarked ? t("Remove bookmark", "移除书签") : t("Bookmark", "添加书签")}
      </Button>}
    </div>}
    {current.ephemeral ? <p role="status">{t("Private preview. Direct mode. No history or bookmarks.",
      "无痕预览。默认直连，不记录历史或书签。")}</p> : <>
    <h3>{t("Bookmarks", "书签")} · {identity.name}</h3>
    {!identity.bookmarks.length && <p>{t("Preview a destination to bookmark it.", "预览目标后可以添加书签。")}</p>}
    {identity.bookmarks.map((item) => <div key={item.url} className="tb-row">
      <Button variant="link" disabled={!identity.enabled} onClick={() => void resolve(item.url)}>{item.url}</Button>
      <Button onClick={() => void save({ action: "unbookmark", url: item.url })}>{t("Remove", "移除")}</Button>
    </div>)}
    </>}
    </>}
    {tabs.map((tab) => tab.port && <PageSurface key={tab.port.owner.surfaceId} port={tab.port}
      active={active && tab.id === selected && ready} t={t} onRevoked={() => {
        if (pages.current.get(tab.id) !== tab.port) return;
        pages.current.delete(tab.id);
        setTabs((all) => all.map((item) => item.port === tab.port
          ? { ...item, port: undefined, error: true } : item));
      }} />)}
  </section>;
}
