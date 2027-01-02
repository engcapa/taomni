import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { ConfirmDialog } from "../../../crates/taomni-plugin-api/frontend/ui/ConfirmDialog";
import { BookmarkDialog, BrowserHome } from "./BrowserHome";
import { DeviceBar, activeTrack } from "./Devices";
import { blankTab, received, useDraftMoves } from "./draftMoves";
import type { DraftChild } from "../../../crates/taomni-plugin-api/frontend/browserDrafts";
import { NavigationBar } from "./NavigationBar";
import { TabStrip, reorder, togglePin, type Tab } from "./TabStrip";
import type { Api, Panel, Destination } from "./control";
import { RouteDialog, useReview } from "./Policy";
import { navigateTab } from "./navigateTab";
import { usePageAdmissions } from "./usePageAdmissions";
import { readerStatus, sourceReady, SourceTab } from "./SourceTab";
import { isMac, toolError, toolFocus, toolShortcut, zoomShortcut, type SourceAction, type ToolDispatch } from "./pageTools";
import { PageSurface, type PagePort, type Status } from "./PageSurface";

export function Workbench({ api, active, t, identity, state, save, choose, busy, destination, consumed, openSettings, reconnect,
  draftWindow, activateDrafts }: Panel & {
  draftWindow?: DraftChild;
  activateDrafts: () => void;
  reconnect?: () => void;
  openSettings: (group: string) => void;
  api: Api; active: boolean; destination?: Destination; consumed: (failed: boolean) => void;
}) {
  const [tabs, setTabs] = useState<Tab[]>(() => {
    let id = 0;
    return draftWindow ? received(draftWindow.initial, () => id++) : [blankTab(0)];
  });
  const [selected, select] = useState(() => tabs.find((tab) => tab.draftId === draftWindow?.initial.selected)?.id ?? 0);
  const [composing, setComposing] = useState(false);
  const [resolutions, countResolution] = useState(0);
  const [copyRequest, setCopyRequest] = useState<Tab["source"]>();
  const [privateRevision, setPrivateRevision] = useState<number>();
  const root = useRef<HTMLElement>(null);
  const [bookmarks, setBookmarks] = useState<HTMLElement | null>(null);
  const [finding, setFinding] = useState<number>();
  const [recent, setRecent] = useState<string[]>([]);
  useEffect(() => {
    setPrivateRevision(undefined);
    if (!active) setBookmarks(null);
  }, [active, state.revision]);
  useEffect(() => { setBookmarks(null); setFinding(undefined); }, [selected]);
  useEffect(() => { if (!identity.enabled) setRecent([]); }, [identity.enabled]);
  const sequence = useRef(tabs.length - 1);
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
      ? { ...tab, port: undefined, status: undefined, tools: undefined, media: undefined, preview: undefined, error: true } : tab));
  }, [api, ready]);
  const input = useRef<HTMLInputElement>(null);
  const { pending, resolving, cancel, cancelLinked, begin, finish, reviewed } =
    usePageAdmissions(api, state, identity.id, active, ready);
  const queued = useRef<{ tab: Tab; incoming?: Destination } | null>(null);
  const latest = useRef({ tabs, selected, active });
  latest.current = { tabs, selected, active };
  const current = tabs.find((tab) => tab.id === selected)!;
  const mediaPrompt = current.media?.tracks.some((track) => track.phase === "ask");
  useEffect(() => {
    if (active) return;
    // Do not leave a hidden capture behind an identity switch or a lock.
    for (const tab of tabs) {
      for (const track of tab.media?.tracks ?? []) {
        if (activeTrack(track) && track.phase !== "stopping") tab.port?.media?.(track, "revoke");
      }
    }
  }, [active, tabs]);
  const source = current.source;
  const parent = source && tabs.find((tab) => tab.id === source.parent && tab.port?.owner === source.owner);
  const code = readerStatus(current, parent);
  useEffect(() => { setCopyRequest(undefined); }, [active, selected, source, code]);
  const preview = current.status?.address
    ? { address: current.status.address, origin: current.status.origin.replace(/\/$/, "") }
    : current.preview;
  const policy = state.networkStatus;
  const review = useReview(JSON.stringify([active, selected, identity.id, state.hostInstance, state.revision,
    policy?.policyRevision, policy?.applicationRevision, policy?.identities[identity.id]?.routeRevision,
    policy?.identities[identity.id]?.tabs, policy?.identities[identity.id]?.downloads]));
  const drafts = useDraftMoves({
    host: state.hostInstance, identity: identity.id, enabled: identity.enabled,
    open: api.openDrafts, child: draftWindow, input, current: latest, sequence,
    busy: busy || resolving || composing || !!review.data || !!bookmarks || !!mediaPrompt || !!copyRequest ||
      privateRevision !== undefined || !!closing.current.size,
    apply: (tabs, selected) => {
      cancel();
      latest.current = { ...latest.current, tabs, selected };
      setTabs(tabs);
      select(selected);
    },
    activate: activateDrafts,
  });
  const bookmarked = identity.bookmarks.some((item) => item.url === preview?.address);

  function patch(change: Partial<Tab>, id = selected) {
    setTabs((all) => all.map((tab) => tab.id === id ? { ...tab, ...change } : tab));
  }
  function switchTab(id: number, focus = false) {
    cancel();
    select(id);
    if (focus) input.current?.focus();
  }
  function add(ephemeral = false) {
    if (tabs.length >= 32) return;
    const id = ++sequence.current;
    setTabs([...tabs, { ...blankTab(id), ephemeral }]);
    switchTab(id, true);
  }
  const last = useRef<Destination | null>(null);
  // Select before presenting a route review. Do not transfer focus, URL
  // or private state to whichever tab happens to be current after an await.
  function openLink(address: string, background: boolean, ephemeral: boolean, incoming?: Destination) {
    const tab = { ...blankTab(++sequence.current, address), ephemeral, submitted: true };
    const snapshot = latest.current;
    latest.current = { ...snapshot, tabs: [...snapshot.tabs, tab] };
    setTabs((all) => [...all, tab]);
    if (background) {
      void resolve(address, tab);
    } else {
      queued.current = { tab, incoming };
      switchTab(tab.id);
    }
  }
  useEffect(() => {
    if (!active || busy || !destination || last.current === destination || queued.current || pending.current ||
      review.data || mediaPrompt || privateRevision !== undefined || bookmarks || copyRequest) return;
    last.current = destination;
    if (destination.revision !== state.revision || tabs.length >= 32) {
      consumed(true);
      return;
    }
    if (!ready) {
      // Keep the original draft-only handoff on an unqualified device.
      // A later change to ready must not replay an old destination.
      const draft = blankTab(++sequence.current, destination.address);
      setTabs((all) => [...all, draft]);
      switchTab(draft.id, true);
      consumed(false);
      return;
    }
    openLink(destination.address, false, false, destination);
  });
  useEffect(() => {
    const request = queued.current;
    if (!request || !tabs.some((item) => item.id === request.tab.id)) return;
    queued.current = null;
    if (!active || busy || current.id !== request.tab.id || !ready ||
      (request.incoming && request.incoming.revision !== state.revision)) {
      if (request.incoming) consumed(true);
      return;
    }
    void resolve(request.tab.draft).finally(() => {
      if (request.incoming) consumed(false);
    });
  });
  async function close(target = selected) {
    if (closing.current.has(target)) return;
    const documentAtClose = root.current?.ownerDocument;
    const focusAtClose = documentAtClose?.activeElement;
    if (target === selected) cancel();
    cancelLinked(target);
    const closingTab = tabs.find((tab) => tab.id === target);
    const port = closingTab?.port;
    const reader = closingTab?.source;
    if (reader) {
      const owner = pages.current.get(reader.parent);
      if (owner?.owner === reader.owner) owner.source?.("close", reader.document);
    }
    if (port) {
      closing.current.add(target);
      try {
        if (!(await port.close(false)) || pages.current.get(target) !== port) return;
        pages.current.delete(target);
      } catch {
        if (pages.current.get(target) === port) patch({ error: true }, target);
        return;
      } finally {
        closing.current.delete(target);
      }
    }
    const snapshot = latest.current;
    const index = snapshot.tabs.findIndex((tab) => tab.id === target);
    if (index < 0) return;
    const rest = snapshot.tabs.filter((tab) => tab.id !== target && tab.source?.parent !== target);
    const next = rest.length ? rest : [blankTab(++sequence.current)];
    const id = next.some((item) => item.id === snapshot.selected) ? snapshot.selected
      : next.find((tab) => tab.id === reader?.parent)?.id ?? next[Math.min(index, next.length - 1)].id;
    latest.current = { ...snapshot, tabs: next, selected: id };
    setTabs(next);
    select(id);
    if (snapshot.active && snapshot.selected === target) {
      if (!reader) {
        // Closing can wait for beforeunload and renderer shutdown. The user
        // may already be working in another control in the same window.
        const doc = root.current?.ownerDocument;
        if (doc && doc === documentAtClose &&
          (doc.activeElement === doc.body || doc.activeElement === focusAtClose)) input.current?.focus();
      }
      else requestAnimationFrame(() => {
        const owner = pages.current.get(reader.parent);
        if (!latest.current.active || latest.current.selected !== reader.parent || owner?.owner !== reader.owner) return;
        const doc = root.current?.ownerDocument;
        if (doc?.activeElement === doc?.body) {
          root.current?.querySelector<HTMLTextAreaElement>('[data-testid="bv2-page-input"]')?.focus();
        }
      });
    }
  }
  function target(tab: Tab): ToolDispatch {
    return (action, doc, hit) => {
      const snapshot = latest.current;
      if (!snapshot.active || snapshot.selected !== tab.id || !tab.port ||
          pages.current.get(tab.id) !== tab.port || closing.current.has(tab.id)) return false;
      if (action !== "viewSource") return tab.port.tool?.(action, doc, hit) ?? false;
      const existing = snapshot.tabs.find((entry) => entry.source?.parent === tab.id);
      if (existing?.source?.owner === tab.port.owner && existing.source.document === doc) {
        switchTab(existing.id);
        return true;
      }
      if (!existing && snapshot.tabs.length >= 32) return false;
      if (!tab.port.tool?.(action, doc)) return false;
      const reader: Tab = { id: ++sequence.current, draft: "", ephemeral: tab.ephemeral, pinned: tab.pinned,
        source: { owner: tab.port.owner, parent: tab.id, document: doc, origin: tab.status?.origin ?? "",
          snapshot: false, wrap: false } };
      setTabs((all) => {
        const next = all.filter((entry) => entry.id !== existing?.id);
        next.splice(next.findIndex((entry) => entry.id === tab.id) + 1, 0, reader);
        return next;
      });
      switchTab(reader.id);
      return true;
    };
  }
  function sourceCommand(action: SourceAction) {
    if (!source || !parent?.port || pages.current.get(source.parent) !== parent.port ||
        !latest.current.active || latest.current.selected !== current.id || code === 19) return;
    if (action === "copy") {
      if (sourceReady(code)) setCopyRequest(source);
      return;
    }
    const dark = document.documentElement.dataset.appTheme === "dark";
    if (parent.port.source?.(action, source.document, dark) && action !== "selectAll") {
      setFinding(undefined);
      patch({ source: { ...source, snapshot: action === "snapshot" || (action !== "original" && source.snapshot),
        wrap: action === "wrap" || (action !== "unwrap" && source.wrap) } });
    }
  }
  const consumedKeys = useRef(new Set<string>());
  function pageKey(event: KeyboardEvent) {
    if (event.target instanceof Element && event.target.closest('[data-testid="bv2-web-dialog"]')) return;
    const code = event.code || event.key;
    if (event.type === "keyup" || event.repeat) {
      if (consumedKeys.current.has(code)) {
        if (event.type === "keyup") consumedKeys.current.delete(code);
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      if (event.type === "keyup") return;
    }
    if (source && active && sourceReady(readerStatus(current, parent)) && !copyRequest &&
        !event.nativeEvent.isComposing && event.keyCode !== 229 && !event.defaultPrevented &&
        toolFocus(event.target, root.current) && !event.shiftKey && !event.altKey &&
        (isMac() ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey) &&
        ["a", "c"].includes(event.key.toLowerCase())) {
      event.preventDefault();
      event.stopPropagation();
      consumedKeys.current.add(code);
      if (!event.repeat) sourceCommand(event.key.toLowerCase() === "a" ? "selectAll" : "copy");
      return;
    }
    const tools = current.tools;
    if (mediaPrompt || !tools || !active || !ready || !current.port || bookmarks || review.data ||
        privateRevision !== undefined || !toolFocus(event.target, root.current)) return;
    const zoom = zoomShortcut(event.nativeEvent);
    if (zoom && tools.document && !tools.pending) {
      event.preventDefault();
      event.stopPropagation();
      consumedKeys.current.add(code);
      if (!event.repeat) current.port.command(zoom);
      return;
    }
    const action = toolShortcut(event.nativeEvent);
    if (!action || !(action === "viewSource" ? tools.source : tools.devTools)) return;
    event.preventDefault();
    event.stopPropagation();
    consumedKeys.current.add(code);
    if (!event.repeat && tools.document && !tools.pending) target(current)(action, tools.document);
  }
  function key(event: KeyboardEvent) {
    if (event.target instanceof Element && event.target.closest('[data-testid="bv2-web-dialog"]')) return;
    if (!active || mediaPrompt || event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229
      || event.altKey || event.repeat || copyRequest || privateRevision !== undefined || bookmarks) return;
    if (event.key === "Tab" && event.ctrlKey && !event.metaKey) {
      event.preventDefault();
      event.stopPropagation();
      const index = tabs.indexOf(current) + (event.shiftKey ? -1 : 1);
      switchTab(tabs[(index + tabs.length) % tabs.length].id, true);
      return;
    }
    if (event.shiftKey) return;
    const mac = /Mac/.test(navigator.platform);
    if (mac ? !event.metaKey || event.ctrlKey : !event.ctrlKey || event.metaKey) return;
    const action = event.key.toLowerCase();
    if (!["l", "t", "w", "f"].includes(action) || (action === "f" && !current.port && !sourceReady(code))) return;
    event.preventDefault();
    event.stopPropagation();
    if (action === "l") { input.current?.focus(); input.current?.select(); }
    else if (action === "t") add();
    else if (action === "f") showFind();
    else void close();
  }

  async function resolve(value: string, background?: Tab) {
    const tab = background ?? current;
    if (!active || !identity.enabled || !value.trim() || busy || closing.current.has(tab.id)) return;
    const controller = begin(tab.id, !!background);
    countResolution((n) => n + 1);
    try {
      await navigateTab({ api, state, identity, ready, workspace, current: tab, signal: controller.signal, value,
        confirm: async (data, signal) => {
          if (background || !await review.review(data, signal)) return false;
          if (!tab.ephemeral && !tab.port) reviewed(controller, data);
          return true;
        },
        focus: () => { if (!background) input.current?.focus(); },
        patch: (change) => patch(change, tab.id),
        attached: (port) => pages.current.set(tab.id, port),
      });
    } finally {
      finish(tab.id, controller);
    }
  }

  function privateTab() {
    if (identity.preferences.network.mode === "direct") add(true);
    else setPrivateRevision(state.revision);
  }
  function showFind() {
    if (!current.port && !sourceReady(code)) return;
    setFinding(selected);
    root.current?.querySelector<HTMLInputElement>(".tb-find input")?.select();
  }
  function visit(tab: Tab, origin: string) {
    if (tab.ephemeral || pages.current.get(tab.id) !== tab.port || !origin) return;
    const site = origin.replace(/\/$/, "");
    setRecent((previous) => [site, ...previous.filter((item) => item !== site)].slice(0, 8));
  }
  function statusChanged(tab: Tab, status: Status) {
    if (pages.current.get(tab.id) !== tab.port) return;
    setTabs((all) => all.map((item) => {
      if (item.port !== tab.port) return item;
      const source = status.origin.replace(/\/$/, "");
      const changed = source && source !== (item.status?.origin || item.preview?.origin)?.replace(/\/$/, "");
      // A URL is transient chrome state, separate from origin-only recent
      // history. A typed draft always wins until submitted or discarded.
      if (status.address) {
        return { ...item, status, draft: item.editing ? item.draft : status.address };
      }
      if (changed && !item.editing && !status.loading) {
        return { ...item, status, draft: status.origin, preview: undefined };
      }
      const address = source === item.status?.origin.replace(/\/$/, "") ? item.status?.address : undefined;
      return { ...item, status: address ? { ...status, address } : status };
    }));
  }
  const panel = { t, state, identity, choose, busy, save };
  return <section className="tb-browsing" ref={root} hidden={!active} onKeyDown={key}
    onKeyDownCapture={pageKey} onKeyUpCapture={pageKey}
    onCompositionStart={(e) => { if (e.target === input.current) setComposing(true); }}
    onCompositionEnd={() => setComposing(false)}
    data-resolutions={resolutions} data-testid={active ? "bv2-workbench" : undefined}>
    {active && <>
      <TabStrip t={t} tabs={tabs} selected={selected} select={switchTab} close={close}
        add={() => add()} addPrivate={privateTab}
        move={(id, target, after) => setTabs((all) => reorder(all, id, target, after))} />
      {source ? <SourceTab t={t} source={source} code={code} privateTab={!!current.ephemeral}
        find={showFind} close={() => void close(selected)} command={sourceCommand} /> :
      <NavigationBar panel={panel} drafts={drafts.actions} dispatch={target(current)} current={current} field={input} ready={ready} resolving={resolving}
        bookmarked={bookmarked} openSettings={openSettings} find={showFind}
        close={() => void close(selected)} pin={() => setTabs((all) => togglePin(all, selected))}
        toggleBookmark={() => {
          if (!preview || current.ephemeral) return;
          void save(bookmarked ? { action: "unbookmark", url: preview.address }
            : { action: "bookmark", url: preview.address, title: preview.origin });
        }}
        showBookmarks={() => {
          if (!current.ephemeral && document.activeElement instanceof HTMLElement) setBookmarks(document.activeElement);
        }}
        edit={(draft) => { cancel(); patch({ draft, editing: true, preview: undefined, error: false }); }}
        restore={() => {
          if (current.editing && current.status?.address) patch({ draft: current.status.address, editing: false });
        }}
        go={() => void resolve(current.draft)} cancel={cancel} />}
      {drafts.stage === "opening" && <div role="status" className="tb-notice">
        {t("Waiting for the new window…", "正在等待新窗口…")}
        <Button onClick={drafts.cancel} data-testid="bv2-cancel-move">{t("Cancel", "取消")}</Button>
      </div>}
      {drafts.stage === "failed" && <p role="alert" data-testid="bv2-move-error">
        {t("The draft window closed or could not connect. Check your tabs and retry.",
          "草稿窗口已关闭或未能连接，请检查标签页后重试。")}
      </p>}
      <DeviceBar tabs={tabs} selected={current} t={t} />
      {copyRequest && source === copyRequest && parent?.port && sourceReady(code) &&
        <ConfirmDialog danger title={t("Copy selected source?", "复制所选源码？")}
          message={t("The selection may contain private data. Copy it to the system clipboard this time?",
            "所选内容可能包含隐私信息。本次是否允许复制到系统剪贴板？")}
          confirmLabel={t("Copy once", "仅本次复制")} cancelLabel={t("Cancel", "取消")}
          onCancel={() => setCopyRequest(undefined)} onConfirm={() => {
            const live = pages.current.get(copyRequest.parent);
            if (latest.current.active && latest.current.selected === current.id && live?.owner === copyRequest.owner)
              live.source?.("copy", copyRequest.document);
            setCopyRequest(undefined);
          }} />}
      {tabs.length >= 32 && <div className="tb-notice" role="status">
        {t("32 tabs open. Close a tab to open another.", "已打开 32 个标签页，关闭一个后可再新建。")}
      </div>}
      {bookmarks && !current.ephemeral && <BookmarkDialog panel={panel} anchor={bookmarks}
        close={() => setBookmarks(null)} open={(url) => void resolve(url)} />}
      {privateRevision === state.revision && <ConfirmDialog title={t("Open a private tab?", "新建无痕标签？")}
        message={t("The new tab will connect directly. It will start blank without this identity’s proxy.",
          "新标签将使用直连，不继承当前身份的代理或网址。")}
        cancelLabel={t("Cancel", "取消")} confirmLabel={t("Open blank tab", "打开空白标签")}
        onCancel={() => setPrivateRevision(undefined)}
        onConfirm={() => { setPrivateRevision(undefined); add(true); }} />}
      <RouteDialog review={review} name={current.ephemeral ? t("Private", "无痕") : identity.name} t={t} />
      {current.tools?.error && <p role="alert" data-testid="bv2-tool-error">
        {toolError(current.tools.error, t)}
      </p>}
      {current.error && <p role="alert" data-page-failure={current.error === true ? "other" : current.error}
        style={{ userSelect: "text" }}>
        {current.error === "admission"
          ? t("The page could not be authorized. Reload your settings and try again.", "页面未获授权，请重新读取设置后再试。")
          : current.error === "pairing"
            ? t("Could not connect to the local browser. Reopen this tab.", "无法连接本机浏览器，请重新打开标签页。")
            : current.error === "startup"
              ? t("The browser engine did not start. Close this tab and try again.", "浏览器引擎未能启动，请关闭标签页后重试。")
              : t("Check the address or reload your settings.", "请检查地址或重新读取设置。")}
        {reconnect && <Button data-testid="bv2-reconnect" onClick={reconnect} busy={busy}>
          {t("Reconnect to browser", "重新连接浏览器")}
        </Button>}
      </p>}
      {!current.port && !source && <BrowserHome panel={panel} current={current} recent={recent} clear={() => setRecent([])}
        focus={() => { input.current?.focus(); input.current?.select(); }} open={(url) => void resolve(url)} />}
    </>}
    {tabs.map((tab) => tab.port && <PageSurface key={tab.port.owner.surfaceId} port={tab.port}
      active={active && (tab.id === selected || tab === parent) && ready} t={t}
      source={tab === parent ? source?.document : undefined} sourceReady={sourceReady(code)}
      finding={finding === (tab === parent ? selected : tab.id)}
      onNewTab={(address, background, document) => {
        if (!active || !ready || busy || tab !== current || tab.tools?.document !== document ||
          !tab.tools.sandboxVerified || pages.current.get(tab.id) !== tab.port || queued.current ||
          pending.current || closing.current.has(tab.id) || mediaPrompt || review.data ||
          privateRevision !== undefined || bookmarks || copyRequest || latest.current.tabs.length >= 32) return;
        openLink(address, background, !!tab.ephemeral);
      }}
      onMedia={(media) => {
        if (pages.current.get(tab.id) === tab.port) patch({ media }, tab.id);
      }}
      tools={tab === parent ? undefined : tab.tools} dispatch={target(tab)} onTools={(tools) => {
        if (pages.current.get(tab.id) === tab.port) patch({ tools }, tab.id);
      }}
      endFind={() => setFinding(undefined)} onStatus={(status) => statusChanged(tab, status)}
      onVisit={(origin) => visit(tab, origin)} onRevoked={() => {
        if (pages.current.get(tab.id) !== tab.port) return;
        pages.current.delete(tab.id);
        const bound = (item: Tab) => item.source?.parent === tab.id && item.source.owner === tab.port?.owner;
        const snapshot = latest.current;
        if (snapshot.tabs.some((item) => bound(item) && item.id === snapshot.selected)) {
          cancel();
          setCopyRequest(undefined);
          select(tab.id);
        }
        setTabs((all) => all.filter((item) => !bound(item)).map((item) => item.port === tab.port
          ? { ...item, port: undefined, status: undefined, tools: undefined, media: undefined, preview: undefined, error: true } : item));
      }} />)}
  </section>;
}
