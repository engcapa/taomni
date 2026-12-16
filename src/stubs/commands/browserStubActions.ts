/**
 * Browser-mode stub action handlers (`browser_apply` switch). Browser preview
 * only; see `browserStubEngine.ts` for navigation/download simulation.
 */
import {
  BROWSER_OPEN_REQUEST_EVENT,
  type BrowserAction,
  type BrowserApplyResult,
  type BrowserDownloadTask,
  type BrowserFindDelta,
  type BrowserOpenRequestEvent,
  type BrowserTab,
} from "../../lib/ipc/browser";
import {
  appendTab,
  browserError,
  browserQa,
  bumpRevision,
  createTab,
  emitDownloadDelta,
  emitFindDelta,
  emitPreferencesChanged,
  emitSnapshot,
  emitTab,
  ensureBlankTab,
  ensureGroup,
  findTab,
  loadState,
  makeLocalTabLocal,
  nextId,
  normalizeOrders,
  pickActiveAfterRemoval,
  removeBlankTabs,
  saveState,
  sortedTabs,
  type BrowserStubState,
  type StubGrant,
  type StubLease,
} from "./browserStubState";
import { emitTo } from "../tauri-event";
import {
  isStubDownloadUrl,
  readBrowserQaScenario,
  resolveStubPage,
} from "../../lib/browser/stubPage";
import { applyLibrary, readHistory } from "./browserStubData";
import { validateSearchTemplate, validateWebUrl } from "../../lib/browser/url";
import { browserDetachedPreviewUrl, browserWindowLabel } from "../../lib/browser/browserWindow";
import { openBrowserLocalPreview } from "./browserLocalBridge";
import {
  applyLocalOpen,
  cancelTabNavigation,
  clearBrowsingData,
  clearDownloadTimer,
  clearLocalTab,
  emitEmptySnapshot,
  mapLocalError,
  offerDownload,
  pruneOffers,
  scheduleDownloadProgress,
  startDownloadTask,
  startNavigation,
  stopTab,
} from "./browserStubEngine";

const TERMINAL_DOWNLOAD_STATES = new Set(["completed", "cancelled", "failed"]);

function scenario(): ReturnType<typeof readBrowserQaScenario> {
  return readBrowserQaScenario();
}

export async function applyAction(state: BrowserStubState, lease: StubLease, action: BrowserAction, requestId?: string): Promise<BrowserApplyResult> {
  const label = lease.label;
  const group = ensureGroup(state, label);
  const bump = () => bumpRevision(state);
  const ok = (result?: unknown): BrowserApplyResult => ({ accepted: true, revision: state.revision, ...(requestId ? { operationId: requestId } : {}), ...(result !== undefined ? { result } : {}) });
  const finish = (emit: "snapshot" | "tab" | "none" = "snapshot", tab?: BrowserTab): BrowserApplyResult => {
    saveState(state);
    if (emit === "snapshot") emitSnapshot(state, label);
    else if (emit === "tab" && tab) emitTab(state, label, tab);
    return ok();
  };
  const requireTab = (tabId: string): BrowserTab => {
    const tab = group.tabs.find((item) => item.id === tabId);
    if (!tab) throw browserError("NOT_FOUND", false);
    return tab;
  };
  const switchTab = (tabId: string) => {
    if (group.activeTabId === tabId) return;
    group.activeTabId = tabId;
  };

  switch (action.type) {
    case "layout": {
      browserQa.layouts.push({ windowLabel: label, rect: action.rect, visible: action.visible, layoutSeq: action.layoutSeq, ts: Date.now() });
      if (browserQa.layouts.length > 256) browserQa.layouts.shift();
      return { accepted: true, revision: state.revision };
    }
    case "focus": {
      browserQa.focus.push({ target: action.target, tabId: action.tabId, ts: Date.now() });
      if (browserQa.focus.length > 128) browserQa.focus.shift();
      return { accepted: true, revision: state.revision };
    }
    case "create": {
      let url: string | null = null;
      if (action.url) {
        const validated = validateWebUrl(action.url);
        if (!validated.ok) throw browserError("INVALID_URL", false);
        url = validated.url.href;
      }
      const tab = createTab(state, { pinned: action.pinned ?? false });
      appendTab(group, tab);
      if (action.active !== false && !action.background) group.activeTabId = tab.id;
      if (group.tabs.length === 1) group.activeTabId = tab.id;
      bump();
      saveState(state);
      emitSnapshot(state, label);
      if (url) startNavigation(state, label, tab, url, { kind: "push" });
      return ok({ tabId: tab.id });
    }
    case "select": {
      const tab = requireTab(action.tabId);
      switchTab(tab.id);
      bump();
      saveState(state);
      emitSnapshot(state, label);
      if (tab.kind === "web" && tab.phase === "deferred" && tab.pendingUrl) {
        startNavigation(state, label, tab, tab.pendingUrl, { kind: "push" });
      }
      return ok();
    }
    case "move": {
      const tab = requireTab(action.tabId);
      const ordered = sortedTabs(group).filter((item) => item.id !== tab.id);
      const index = Math.max(0, Math.min(ordered.length, action.toIndex));
      ordered.splice(index, 0, tab);
      ordered.forEach((item, position) => { item.order = position; });
      bump();
      return finish("snapshot");
    }
    case "pin": {
      const tab = requireTab(action.tabId);
      tab.pinned = action.pinned ?? !tab.pinned;
      const ordered = sortedTabs(group);
      ordered.sort((a, b) => Number(b.pinned) - Number(a.pinned) || a.order - b.order);
      ordered.forEach((item, position) => { item.order = position; });
      bump();
      return finish("snapshot");
    }
    case "navigate": {
      const tab = requireTab(action.tabId);
      if (tab.kind === "local") throw browserError("UNSUPPORTED", false);
      const validated = validateWebUrl(action.url);
      if (!validated.ok) throw browserError("INVALID_URL", false);
      const href = validated.url.href;
      const sc = scenario();
      if (isStubDownloadUrl(href, sc)) {
        offerDownload(state, label, tab.id, href);
        return ok({ download: true });
      }
      startNavigation(state, label, tab, href, { kind: "push" });
      return ok();
    }
    case "back": {
      const tab = requireTab(action.tabId);
      const stack = state.tabHistory[tab.id];
      if (!stack || stack.index <= 0) return ok();
      const target = stack.entries[stack.index - 1];
      startNavigation(state, label, tab, target, { kind: "traverse", historyIndex: stack.index - 1 });
      return ok();
    }
    case "forward": {
      const tab = requireTab(action.tabId);
      const stack = state.tabHistory[tab.id];
      if (!stack || stack.index >= stack.entries.length - 1) return ok();
      const target = stack.entries[stack.index + 1];
      startNavigation(state, label, tab, target, { kind: "traverse", historyIndex: stack.index + 1 });
      return ok();
    }
    case "reload": {
      const tab = requireTab(action.tabId);
      if (tab.kind === "local") {
        if (!tab.local) throw browserError("NOT_FOUND", false);
        return ok();
      }
      const target = tab.committedUrl ?? tab.pendingUrl;
      if (!target) return ok();
      startNavigation(state, label, tab, target, { kind: "reload" });
      return ok();
    }
    case "stop": {
      const tab = requireTab(action.tabId);
      stopTab(state, label, tab);
      return ok();
    }
    case "zoom": {
      const tab = requireTab(action.tabId);
      if (action.reset) {
        tab.zoom = 1;
      } else {
        const delta = action.delta ?? 0;
        const levels = [0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2];
        if (Number.isInteger(delta) && Math.abs(delta) >= 1) {
          // Core uses integer level-index steps (delta ±1) and clamps at the
          // ends of ZOOM_LEVELS; mirror that so browser preview matches native.
          let index = 0;
          for (let i = 1; i < levels.length; i += 1) {
            if (Math.abs(levels[i] - tab.zoom) < Math.abs(levels[index] - tab.zoom)) index = i;
          }
          index = Math.min(levels.length - 1, Math.max(0, index + delta));
          tab.zoom = levels[index];
        } else {
          tab.zoom = Math.max(0.5, Math.min(2, Math.round((tab.zoom + delta) * 100) / 100));
        }
      }
      bump();
      return finish("tab", tab);
    }
    case "find": {
      const tab = requireTab(action.tabId);
      if (action.clear || !action.text) {
        const delta: BrowserFindDelta = { tabId: tab.id, navId: tab.navId, query: "", matches: 0, current: 0, failed: false };
        emitFindDelta(state, label, delta);
        return ok();
      }
      const text = action.text;
      let matches = 0;
      let failed = false;
      if (tab.kind !== "web" || tab.phase !== "ready" || !tab.committedUrl) {
        failed = true;
      } else {
        const page = resolveStubPage(tab.committedUrl, scenario());
        const haystack = [page.title, page.heading, page.query ?? "", "Browser QA Home", "Page A", "Page B"].join(" ").toLowerCase();
        const needle = text.toLowerCase();
        let from = 0;
        while (needle && (from = haystack.indexOf(needle, from)) >= 0) {
          matches += 1;
          from += needle.length;
        }
      }
      const previous = useFindCurrent(tab.id);
      let current = 0;
      if (matches > 0) {
        if (action.direction === "previous") current = previous <= 1 ? matches : previous - 1;
        else current = previous >= matches ? 1 : previous + 1;
      }
      emitFindDelta(state, label, { tabId: tab.id, navId: tab.navId, query: text, matches, current, failed });
      return ok();
    }
    case "close":
    case "closeOthers":
    case "closeRight":
    case "closeAll": {
      const activeBefore = group.activeTabId;
      const activeIndex = sortedTabs(group).findIndex((item) => item.id === activeBefore);
      let removed: BrowserTab[] = [];
      if (action.type === "close") {
        const tab = requireTab(action.tabId);
        removed = [tab];
      } else if (action.type === "closeOthers") {
        const keep = requireTab(action.tabId);
        removed = group.tabs.filter((item) => item.id !== keep.id);
      } else if (action.type === "closeRight") {
        const anchor = requireTab(action.tabId);
        const ordered = sortedTabs(group);
        const index = ordered.findIndex((item) => item.id === anchor.id);
        removed = ordered.slice(index + 1);
        if (removed.length === 0) return ok();
      } else {
        removed = [...group.tabs];
      }
      for (const tab of removed) {
        cancelTabNavigation(tab.id);
        clearLocalTab(state, tab);
        if (tab.kind === "web" && tab.committedUrl) state.closedStack.push({ url: tab.committedUrl, title: tab.title });
      }
      if (state.closedStack.length > 20) state.closedStack.splice(0, state.closedStack.length - 20);
      const removedIds = new Set(removed.map((item) => item.id));
      group.tabs = group.tabs.filter((item) => !removedIds.has(item.id));
      normalizeOrders(group);
      if (action.type === "closeAll") {
        const blank = ensureBlankTab(state, label);
        group.activeTabId = blank.id;
      } else if (action.type === "closeOthers") {
        group.activeTabId = action.tabId;
      } else if (action.type === "closeRight") {
        if (group.activeTabId && removedIds.has(group.activeTabId)) {
          group.activeTabId = pickActiveAfterRemoval(group.tabs, activeIndex, null);
        }
        if (!group.activeTabId) group.activeTabId = pickActiveAfterRemoval(group.tabs, activeIndex, null);
      } else {
        if (group.tabs.length === 0) {
          const blank = ensureBlankTab(state, label);
          group.activeTabId = blank.id;
        } else if (group.activeTabId && removedIds.has(group.activeTabId)) {
          group.activeTabId = pickActiveAfterRemoval(group.tabs, activeIndex, null);
        } else if (!group.activeTabId) {
          group.activeTabId = pickActiveAfterRemoval(group.tabs, activeIndex, null);
        }
      }
      bump();
      return finish("snapshot");
    }
    case "reopen": {
      const entry = state.closedStack.pop();
      if (!entry) return ok({ reopened: false });
      removeBlankTabs(state, group);
      const tab = createTab(state);
      appendTab(group, tab);
      group.activeTabId = tab.id;
      bump();
      saveState(state);
      emitSnapshot(state, label);
      startNavigation(state, label, tab, entry.url, { kind: "push" });
      return ok({ reopened: true, tabId: tab.id });
    }
    case "session.restore": {
      const pending = state.pendingRestore;
      if (!pending) return ok({ restored: 0 });
      if (action.generation !== undefined && action.generation !== pending.generation) return ok({ restored: 0 });
      const restorable = pending.entries.filter((entry) => entry.status === "restorable");
      if (restorable.length === 0) return ok({ restored: 0 });
      removeBlankTabs(state, group);
      const created: { tab: BrowserTab; entry: typeof restorable[number]; index: number }[] = [];
      restorable.forEach((entry, index) => {
        const tab = createTab(state, { kind: entry.kind, pinned: entry.pinned, title: entry.title || "", phase: entry.kind === "web" ? "deferred" : "blank" });
        appendTab(group, tab);
        const active = index === restorable.length - 1;
        if (entry.kind === "web" && entry.url) {
          tab.pendingUrl = entry.url;
          tab.phase = "deferred";
        } else if (entry.kind === "local" && entry.path) {
          tab.local = {
            path: entry.path,
            name: entry.path.split(/[\\/]/).pop() ?? entry.path,
            readOnlyReason: entry.readOnlyReason,
            allowScripts: state.preferences.localHtml.scripts,
            allowNetwork: false,
            needsOpen: true,
            documentGeneration: 0,
            source: entry.source ?? "local",
            proxyMode: state.preferences.localHtml.network.mode,
          };
          tab.phase = "blank";
        }
        created.push({ tab, entry, index: index + 1 });
        void active;
      });
      const activeItem = created[created.length - 1];
      if (activeItem) group.activeTabId = activeItem.tab.id;
      state.pendingRestore = null;
      bump();
      saveState(state);
      emitSnapshot(state, label);
      if (activeItem && activeItem.tab.kind === "web" && activeItem.tab.pendingUrl) {
        startNavigation(state, label, activeItem.tab, activeItem.tab.pendingUrl, { kind: "push" });
      }
      return ok({ restored: created.length });
    }
    case "session.defer": {
      if (state.pendingRestore) {
        state.pendingRestore = { ...state.pendingRestore, promptDismissed: true };
        bump();
        return finish("snapshot");
      }
      return ok();
    }
    case "session.discard": {
      if (state.pendingRestore) {
        state.pendingRestore = null;
        bump();
        return finish("snapshot");
      }
      return ok();
    }
    case "history.read":
      return ok(readHistory(state, action));
    case "history.remove": {
      state.history = state.history.filter((entry) => entry.id !== action.id);
      saveState(state);
      return ok({ removed: true });
    }
    case "history.clear": {
      const result = clearBrowsingData(state, action);
      saveState(state);
      if (action.clearRestore) emitSnapshot(state, label);
      return ok(result);
    }
    case "library.read":
      return ok({ bookmarks: state.bookmarks });
    case "library.apply":
      return ok(applyLibrary(state, action.operation));
    case "siteData.clear": {
      saveState(state);
      return ok({ cleared: ["siteData"], failed: [] });
    }
    case "preferences.read":
      return ok(state.preferences);
    case "preferences.write": {
      if (action.expectedRevision !== state.preferences.revision) {
        return { accepted: false, revision: state.revision, result: { accepted: false, conflict: true, revision: state.preferences.revision } };
      }
      const check = validateSearchTemplate(action.preferences.searchTemplate);
      if (!check.ok) throw browserError("INVALID_URL", false);
      state.preferences = { ...action.preferences, revision: state.preferences.revision + 1 };
      saveState(state);
      emitPreferencesChanged(state);
      return ok(state.preferences);
    }
    case "network.read":
      return ok(state.preferences.network);
    case "network.write": {
      state.preferences = {
        ...state.preferences,
        revision: state.preferences.revision + 1,
        network: action.network,
      };
      const paused: BrowserDownloadTask[] = [];
      for (const task of state.downloads) {
        if (task.state === "downloading" || task.state === "connecting" || task.state === "verifying") {
          clearDownloadTimer(task.id);
          task.state = "paused";
          task.canPause = false;
          task.canResume = true;
          task.routeChanged = true;
          task.route = action.network.mode;
          task.updatedAt = Date.now();
          task.version += 1;
          paused.push(task);
        }
      }
      bump();
      saveState(state);
      for (const task of paused) emitDownloadDelta(state, { task: { ...task } });
      emitPreferencesChanged(state);
      return ok(state.preferences.network);
    }
    case "transfer.prepare": {
      const sourceTabs = action.tabIds.map((id) => group.tabs.find((item) => item.id === id)).filter((item): item is BrowserTab => !!item);
      if (sourceTabs.length === 0 || sourceTabs.length !== action.tabIds.length) throw browserError("NOT_FOUND", false);
      const transferId = nextId(state, "transfer");
      const oldActive = group.activeTabId;
      const oldIndex = sortedTabs(group).findIndex((item) => item.id === oldActive);
      const movedActive = sourceTabs.find((item) => item.id === oldActive)?.id ?? sourceTabs[sourceTabs.length - 1].id;
      if (action.target === "detached") {
        const windowId = `b${nextId(state, "win").replace(/[^a-z0-9]/gi, "")}${Math.random().toString(36).slice(2, 8)}`;
        const targetLabel = browserWindowLabel(windowId);
        const targetGroup = ensureGroup(state, targetLabel);
        const snapshotSource = group.tabs.filter((item) => !action.tabIds.includes(item.id));
        group.tabs = snapshotSource;
        for (const tab of sourceTabs) appendTab(targetGroup, tab);
        targetGroup.activeTabId = movedActive;
        if (group.tabs.length === 0) {
          delete state.groups[label];
        } else {
          normalizeOrders(group);
          if (!group.activeTabId || !group.tabs.some((item) => item.id === group.activeTabId)) {
            group.activeTabId = pickActiveAfterRemoval(group.tabs, oldIndex, null);
          }
        }
        bump();
        saveState(state);
        let opened: Window | null = null;
        if (!label.startsWith("browser-")) {
          try {
            opened = window.open(browserDetachedPreviewUrl(windowId), `taomni_browser_${windowId}`, "width=1100,height=720,resizable=yes,scrollbars=yes");
          } catch {
            opened = null;
          }
          if (!opened) {
            // Roll back: tabs stay in the source window.
            const fresh = loadState();
            const revertTarget = fresh.groups[targetLabel];
            const revertSource = ensureGroup(fresh, label);
            for (const tab of revertTarget?.tabs ?? []) revertSource.tabs.push(tab);
            delete fresh.groups[targetLabel];
            normalizeOrders(revertSource);
            revertSource.activeTabId = revertSource.tabs.some((item) => item.id === oldActive) ? oldActive : (revertSource.tabs[0]?.id ?? null);
            saveState(fresh);
            emitSnapshot(fresh, label);
            throw browserError("UNAVAILABLE", true, "popup-blocked");
          }
        }
        if (state.groups[label]) emitSnapshot(state, label);
        else emitEmptySnapshot(state, label, group.id);
        return ok({ transferId, windowLabel: targetLabel, windowId, groupId: targetGroup.id });
      }
      // target === "main": merge into the main group.
      const mainGroup = ensureGroup(state, "main");
      group.tabs = group.tabs.filter((item) => !action.tabIds.includes(item.id));
      for (const tab of sourceTabs) appendTab(mainGroup, tab);
      normalizeOrders(mainGroup);
      mainGroup.activeTabId = movedActive;
      if (label !== "main") {
        if (group.tabs.length === 0) {
          delete state.groups[label];
        } else {
          normalizeOrders(group);
          if (!group.activeTabId || !group.tabs.some((item) => item.id === group.activeTabId)) {
            group.activeTabId = pickActiveAfterRemoval(group.tabs, oldIndex, null);
          }
        }
      }
      bump();
      saveState(state);
      if (label !== "main") {
        if (state.groups[label]) emitSnapshot(state, label);
        else emitEmptySnapshot(state, label, group.id);
      }
      emitSnapshot(state, "main");
      const openRequest: BrowserOpenRequestEvent = {
        operationId: nextId(state, "op"),
        groupId: mainGroup.id,
        resource: { kind: "home" },
        mode: "open",
      };
      void emitTo("main", BROWSER_OPEN_REQUEST_EVENT, openRequest);
      return ok({ transferId, windowLabel: "main", groupId: mainGroup.id });
    }
    case "transfer.ready":
    case "transfer.abort":
      return ok();
    case "download.choose": {
      pruneOffers(state);
      const offer = state.offers.find((item) => item.offerId === action.offerId);
      if (!offer) throw browserError("NOT_FOUND", false, "offer-expired");
      if (!action.path) {
        state.offers = state.offers.filter((item) => item.offerId !== offer.offerId);
        state.decisions = state.decisions.filter((item) => item.offerId !== offer.offerId);
        delete state.offerMeta[offer.offerId];
        saveState(state);
        emitDownloadDelta(state, { removedOfferId: offer.offerId });
        browserQa.downloads.push({ event: "choose-cancelled", offerId: offer.offerId, ts: Date.now() });
        return ok({ cancelled: true });
      }
      const meta = state.offerMeta[offer.offerId] ?? { existing: false };
      if (meta.existing && !action.overwrite) {
        const decision = {
          decisionId: nextId(state, "dec"),
          kind: "overwrite",
          offerId: offer.offerId,
          fileName: action.path.split(/[\\/]/).pop() || offer.suggestedName,
          targetPath: action.path,
        };
        state.decisions.push(decision);
        saveState(state);
        emitDownloadDelta(state, { decision: { ...decision } });
        browserQa.downloads.push({ event: "overwrite-decision", offerId: offer.offerId, taskId: decision.decisionId, ts: Date.now() });
        return ok({ decision });
      }
      const task = startDownloadTask(state, offer.offerId, action.path);
      return ok({ taskId: task?.id });
    }
    case "download.answer": {
      const decision = state.decisions.find((item) => item.decisionId === action.decisionId);
      if (!decision) throw browserError("NOT_FOUND", false);
      state.decisions = state.decisions.filter((item) => item.decisionId !== action.decisionId);
      saveState(state);
      emitDownloadDelta(state, { removedDecisionId: decision.decisionId });
      if (action.choice === "overwrite" && decision.offerId) {
        const offer = state.offers.find((item) => item.offerId === decision.offerId);
        if (!offer || !decision.targetPath) throw browserError("NOT_FOUND", false, "offer-expired");
        const task = startDownloadTask(state, offer.offerId, decision.targetPath);
        return ok({ taskId: task?.id });
      }
      if (action.choice === "restart" && decision.taskId) {
        state.downloads = state.downloads.filter((item) => item.id !== decision.taskId);
        saveState(state);
        return ok();
      }
      if (action.choice === "cleanup" && decision.taskId) {
        const task = state.downloads.find((item) => item.id === decision.taskId);
        if (task) {
          task.canCleanup = false;
          task.updatedAt = Date.now();
          task.version += 1;
          saveState(state);
          emitDownloadDelta(state, { task: { ...task } });
        }
        return ok();
      }
      if (action.choice === "cancel" && decision.offerId) {
        state.offers = state.offers.filter((item) => item.offerId !== decision.offerId);
        delete state.offerMeta[decision.offerId];
        saveState(state);
        emitDownloadDelta(state, { removedOfferId: decision.offerId });
      }
      return ok();
    }
    case "download.pause": {
      const task = state.downloads.find((item) => item.id === action.taskId);
      if (!task) throw browserError("NOT_FOUND", false);
      if (task.state === "connecting" || task.state === "downloading") {
        clearDownloadTimer(task.id);
        task.state = "paused";
        task.canPause = false;
        task.canResume = true;
        task.updatedAt = Date.now();
        task.version += 1;
      }
      bump();
      saveState(state);
      emitDownloadDelta(state, { task: { ...task } });
      browserQa.downloads.push({ event: "pause", taskId: task.id, state: task.state, ts: Date.now() });
      return ok();
    }
    case "download.resume": {
      const task = state.downloads.find((item) => item.id === action.taskId);
      if (!task) throw browserError("NOT_FOUND", false);
      if (task.state === "paused") {
        task.state = "connecting";
        task.canPause = true;
        task.canResume = false;
        task.updatedAt = Date.now();
        task.version += 1;
        bump();
        saveState(state);
        emitDownloadDelta(state, { task: { ...task } });
        scheduleDownloadProgress(task.id);
        browserQa.downloads.push({ event: "resume", taskId: task.id, state: task.state, ts: Date.now() });
      }
      return ok();
    }
    case "download.cancel": {
      const task = state.downloads.find((item) => item.id === action.taskId);
      if (!task) throw browserError("NOT_FOUND", false);
      if (!TERMINAL_DOWNLOAD_STATES.has(task.state)) {
        clearDownloadTimer(task.id);
        task.state = "cancelled";
        task.canPause = false;
        task.canResume = false;
        task.canCancel = false;
        task.canRetry = false;
        task.canCleanup = true;
        task.updatedAt = Date.now();
        task.version += 1;
        bump();
        saveState(state);
        emitDownloadDelta(state, { task: { ...task } });
        browserQa.downloads.push({ event: "cancelled", taskId: task.id, state: "cancelled", ts: Date.now() });
      }
      return ok();
    }
    case "download.retry": {
      const task = state.downloads.find((item) => item.id === action.taskId);
      if (!task) throw browserError("NOT_FOUND", false);
      clearDownloadTimer(task.id);
      task.state = "connecting";
      task.receivedBytes = 0;
      task.percent = 0;
      task.error = undefined;
      task.restartReason = undefined;
      task.canPause = true;
      task.canCancel = true;
      task.canRetry = false;
      task.canCleanup = false;
      task.restarted = true;
      task.updatedAt = Date.now();
      task.version += 1;
      bump();
      saveState(state);
      emitDownloadDelta(state, { task: { ...task } });
      scheduleDownloadProgress(task.id);
      browserQa.downloads.push({ event: "retry", taskId: task.id, state: "connecting", ts: Date.now() });
      return ok();
    }
    case "download.removeRecord": {
      clearDownloadTimer(action.taskId);
      state.downloads = state.downloads.filter((item) => item.id !== action.taskId);
      delete state.offerMeta[action.taskId];
      saveState(state);
      emitDownloadDelta(state, { removedTaskId: action.taskId });
      browserQa.downloads.push({ event: "remove", taskId: action.taskId, ts: Date.now() });
      return ok();
    }
    case "download.cleanup": {
      const task = state.downloads.find((item) => item.id === action.taskId);
      if (!task) throw browserError("NOT_FOUND", false);
      task.canCleanup = false;
      task.updatedAt = Date.now();
      task.version += 1;
      saveState(state);
      emitDownloadDelta(state, { task: { ...task } });
      browserQa.downloads.push({ event: "cleanup", taskId: task.id, state: task.state, ts: Date.now() });
      return ok();
    }
    case "download.reveal": {
      const task = state.downloads.find((item) => item.id === action.taskId);
      if (!task) throw browserError("NOT_FOUND", false);
      browserQa.downloads.push({ event: "reveal", taskId: task.id, ts: Date.now() });
      return ok();
    }
    case "local.open":
      return await applyLocalOpen(state, label, action);
    case "local.reload": {
      const tab = requireTab(action.tabId);
      if (!tab.local) throw browserError("NOT_FOUND", false);
      const grant: StubGrant = { path: tab.local.path, name: tab.local.name, source: tab.local.source, readOnlyReason: tab.local.readOnlyReason, expiresAt: Date.now() + 1000 };
      const generation = tab.local.documentGeneration + 1;
      try {
        const preview = await openBrowserLocalPreview({
          tabId: tab.id,
          path: grant.path,
          name: grant.name,
          source: grant.source,
          allowScripts: tab.local.allowScripts,
          allowNetwork: tab.local.allowNetwork,
          proxyMode: tab.local.proxyMode ?? state.preferences.localHtml.network.mode,
          documentGeneration: generation,
        });
        const fresh = loadState();
        const located = findTab(fresh, tab.id);
        if (!located) throw browserError("STALE_OWNER", true);
        located.tab.local = { ...(located.tab.local ?? makeLocalTabLocal(grant, false, fresh.preferences)), preview, documentGeneration: generation, needsOpen: false };
        located.tab.phase = "ready";
        located.tab.error = undefined;
        bumpRevision(fresh);
        saveState(fresh);
        emitSnapshot(fresh, located.label);
        return { accepted: true, revision: fresh.revision, result: { tabId: tab.id, local: located.tab.local } };
      } catch (error) {
        throw mapLocalError(error);
      }
    }
    case "local.network": {
      const tab = requireTab(action.tabId);
      if (!tab.local) throw browserError("NOT_FOUND", false);
      const allow = action.allow;
      try {
        const preview = await openBrowserLocalPreview({
          tabId: tab.id,
          path: tab.local.path,
          name: tab.local.name,
          source: tab.local.source,
          allowScripts: tab.local.allowScripts,
          allowNetwork: allow,
          proxyMode: tab.local.proxyMode ?? state.preferences.localHtml.network.mode,
          documentGeneration: tab.local.documentGeneration + 1,
        });
        const fresh = loadState();
        const located = findTab(fresh, tab.id);
        if (!located || !located.tab.local) throw browserError("STALE_OWNER", true);
        located.tab.local = { ...located.tab.local, allowNetwork: preview.allowNetwork, preview, documentGeneration: located.tab.local.documentGeneration + 1 };
        bumpRevision(fresh);
        saveState(fresh);
        emitSnapshot(fresh, located.label);
        return { accepted: true, revision: fresh.revision, result: { tabId: tab.id, local: located.tab.local } };
      } catch (error) {
        throw mapLocalError(error);
      }
    }
    default:
      throw browserError("UNSUPPORTED", false);
  }
}

const findCurrentByTab = new Map<string, number>();
function useFindCurrent(tabId: string): number {
  return findCurrentByTab.get(tabId) ?? 0;
}
void useFindCurrent;



/** Reset find-progress tracking between tests. */
export function resetBrowserStubActionsForTests(): void {
  findCurrentByTab.clear();
}
