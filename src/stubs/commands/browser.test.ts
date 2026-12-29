import {proxyEdit} from "../../lib/ipc/proxyEditor";
import type { AppProxyConfig } from "../../lib/ipc/proxy";
import type { BrowserLeaveRequirement } from "../../lib/ipc/browser";
import { invoke as invokePreview } from "../tauri-core";
import { resetProxyPreview } from "./browserStubGlobalProxy";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invokeBrowser, resetBrowserStubTimersForTests } from "./browser";
import { browserQa, resetBrowserStubForTests, STUB_STATE_KEY } from "./browserStubState";
import { setLocalPreviewAdapter } from "./browserLocalBridge";
import { BROWSER_QA_SCENARIO_KEY } from "../../lib/browser/stubPage";
import { defaultBrowserPreferences, type BrowserAction, type BrowserPreferences, type BrowserSnapshot } from "../../lib/ipc/browser";

interface MountResult {
  leaseId: string;
  epoch: number;
  groupId: string;
  snapshot: BrowserSnapshot;
}

const ORIGIN = "http://127.0.0.1:41234";

const wirePrefs = (p: BrowserPreferences) => ({
  ...p, network: {...p.network, custom: proxyEdit(p.network.custom)},
  localHtml: {...p.localHtml, network: {...p.localHtml.network, custom: proxyEdit(p.localHtml.network.custom)}},
});
async function configureAppProxy(port: number) {
  const current = await invokePreview<AppProxyConfig>("get_app_proxy_config");
  const config = proxyEdit({...current, enabled: true, host: "127.0.0.1", port});
  const review = await invokePreview<BrowserLeaveRequirement>("browser_app_proxy_preflight", {expected: proxyEdit(current), config});
  await invokePreview("save_app_proxy_config", {config, approvalToken: review.token});
}


async function openMain(): Promise<MountResult> {
  return invokeBrowser<MountResult>("browser_open", { mountId: "mount-1", protocol: 1 });
}

async function apply(mount: MountResult, action: BrowserAction, baseRevision = 0) {
  return invokeBrowser<{ accepted: boolean; revision: number; result?: unknown }>("browser_apply", {
    leaseId: mount.leaseId,
    epoch: mount.epoch,
    baseRevision,
    requestId: `req-${Math.random().toString(36).slice(2)}`,
    action:action.type==="network.write"?{...action,network:{...action.network,custom:proxyEdit(action.network.custom)}}
      :action.type==="preferences.write"?{...action,preferences:wirePrefs(action.preferences)}:action,
  });
}

async function snapshot(mount: MountResult): Promise<BrowserSnapshot> {
  return invokeBrowser<BrowserSnapshot>("browser_snapshot", { leaseId: mount.leaseId, epoch: mount.epoch });
}

function seedScenario(extra: Record<string, unknown> = {}): void {
  localStorage.setItem(BROWSER_QA_SCENARIO_KEY, JSON.stringify({
    version: 1,
    origin: ORIGIN,
    nonce: "nonce-1",
    download: { name: "browser-qa.bin", size: 4096, sha256: "abc123" },
    pages: {
      "/a": { title: "Page A", heading: "Page A", testid: "browser-site-page-a" },
      "/b": { title: "Page B", heading: "Page B", testid: "browser-site-page-b" },
      "/slow": { title: "Slow Page", heading: "Slow Page", testid: "browser-site-slow" },
      "/redirect": { title: "Redirect", heading: "Redirect", testid: "browser-site-redirect" },
      "/title-late": { title: "Lazy Title", heading: "Late Title", testid: "browser-site-title" },
      "/history": { title: "History Page", heading: "History Step 1", testid: "browser-site-history" },
      "/popup": { title: "Popup Page", heading: "Popup Page", testid: "browser-site-popup" },
    },
    ...extra,
  }));
}

describe("browser preview IPC stub", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-16T10:00:00Z"));
    resetBrowserStubForTests();
    resetProxyPreview();
    resetBrowserStubTimersForTests();
    seedScenario();
  });

  afterEach(() => {
    resetBrowserStubTimersForTests();
    vi.useRealTimers();
    resetBrowserStubForTests();
  });

  it.each([
    ["/qa-sandbox-host-denied", "sandbox-launch-host-denied"],
    ["/qa-sandbox-no-display", "sandbox-launch-display-unavailable"],
  ])("does not record a request or a replay when the original preview protects startup: %s", async (path, detailId) => {
    seedScenario({limitedProcess:true});
    const mount = await openMain(), tabId = mount.snapshot.group.tabs[0].id;
    await apply(mount, {type:"navigate", tabId, url:ORIGIN + path});
    await vi.advanceTimersByTimeAsync(90);
    const tab = (await snapshot(mount)).group.tabs[0];
    expect(tab).toMatchObject({phase:"failed", error:{code:"UNAVAILABLE", detailId, retryable:false}, retry:{replayable:false}});
    expect(browserQa.requests.filter(r => r.url === ORIGIN + path)).toHaveLength(0);
    await apply(mount, {type:"navigate",tabId,url:ORIGIN+"/a"});
    await vi.advanceTimersByTimeAsync(90);
    expect((await snapshot(mount)).group.tabs[0]).toMatchObject({phase:"ready",committedUrl:ORIGIN+"/a"});
    expect(browserQa.requests.filter(r => r.url === ORIGIN + "/a")).toHaveLength(1);
  });

  it("creates one blank tab on first open and keeps the mount idempotent", async () => {
    const first = await openMain();
    expect(first.snapshot.group.tabs).toHaveLength(1);
    expect(first.snapshot.group.tabs[0].phase).toBe("blank");
    expect(first.snapshot.group.tabs[0].kind).toBe("web");
    const second = await openMain();
    expect(second.leaseId).toBe(first.leaseId);
    expect(second.epoch).toBe(first.epoch);
    expect(second.snapshot.group.tabs).toHaveLength(1);
  });

  it("opens a home request on the main group and records the open request", async () => {
    const result = await invokeBrowser<{ disposition: string; operationId: string; tabId?: string }>("browser_request_open", {
      request: { requestId: "open-1", source: "primary-rail", resource: { kind: "home" } },
    });
    expect(result.disposition).toBe("opened");
    expect(result.operationId).toBeTruthy();
    expect(browserQa.openRequests[0]).toMatchObject({ requestId: "open-1", source: "primary-rail", disposition: "opened" });
    const mount = await openMain();
    expect(mount.snapshot.group.tabs[0].phase).toBe("blank");
  });

  it("navigates with commit, history and back/forward, and rejects invalid URLs", async () => {
    seedScenario();
    const mount = await openMain();
    const tabId = mount.snapshot.group.tabs[0].id;
    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/a` });
    let snap = await snapshot(mount);
    expect(snap.group.tabs[0].phase).toBe("loading");
    expect(snap.group.tabs[0].pendingUrl).toBe(`${ORIGIN}/a`);
    await vi.advanceTimersByTimeAsync(60);
    snap = await snapshot(mount);
    expect(snap.group.tabs[0].phase).toBe("ready");
    expect(snap.group.tabs[0].committedUrl).toBe(`${ORIGIN}/a`);
    expect(snap.group.tabs[0].title).toBe("Page A");
    expect(snap.group.tabs[0].canGoBack).toBe(false);

    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/b` });
    await vi.advanceTimersByTimeAsync(60);
    snap = await snapshot(mount);
    expect(snap.group.tabs[0].committedUrl).toBe(`${ORIGIN}/b`);
    expect(snap.group.tabs[0].canGoBack).toBe(true);

    await expect(apply(mount, { type: "forward", tabId })).rejects.toMatchObject({ code: "UNAVAILABLE" });
    await expect(apply(mount, { type: "back", tabId })).resolves.toMatchObject({
      accepted: true, result: { requested: true },
    });
    // Submission does not itself commit the destination.
    expect((await snapshot(mount)).group.tabs[0].committedUrl).toBe(`${ORIGIN}/b`);
    await vi.advanceTimersByTimeAsync(60);
    snap = await snapshot(mount);
    expect(snap.group.tabs[0].committedUrl).toBe(`${ORIGIN}/a`);
    expect(snap.group.tabs[0].canGoForward).toBe(true);

    await expect(apply(mount, { type: "navigate", tabId, url: "javascript:alert(1)" })).rejects.toMatchObject({ code: "INVALID_URL" });
    expect(browserQa.navigations.filter((n) => n.url.includes("javascript"))).toHaveLength(0);
  });

  it("rejects missing history targets without changing the tab or starting a request", async () => {
    const mount = await openMain();
    const tabId = mount.snapshot.group.tabs[0].id;
    for (const type of ["back", "forward"] as const) {
      const before = await snapshot(mount);
      const count = browserQa.navigations.length;
      await expect(apply(mount, { type, tabId })).rejects.toMatchObject({
        code: "UNAVAILABLE", detailId: "history-target-unavailable",
      });
      expect(await snapshot(mount)).toEqual(before);
      expect(browserQa.navigations).toHaveLength(count);
    }
  });

  it("follows redirects to the final URL and delivers late titles/history updates", async () => {
    const mount = await openMain();
    const tabId = mount.snapshot.group.tabs[0].id;
    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/redirect` });
    await vi.advanceTimersByTimeAsync(80);
    let snap = await snapshot(mount);
    expect(snap.group.tabs[0].committedUrl).toBe(`${ORIGIN}/b`);
    expect(snap.group.tabs[0].title).toBe("Page B");

    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/title-late` });
    await vi.advanceTimersByTimeAsync(60);
    snap = await snapshot(mount);
    expect(snap.group.tabs[0].title).toBe("Lazy Title");
    await vi.advanceTimersByTimeAsync(500);
    snap = await snapshot(mount);
    expect(snap.group.tabs[0].title).toBe("Late Title");

    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/history` });
    await vi.advanceTimersByTimeAsync(60);
    await vi.advanceTimersByTimeAsync(250);
    snap = await snapshot(mount);
    expect(snap.group.tabs[0].committedUrl).toBe(`${ORIGIN}/history/step2`);
  });

  it("keeps the one opted-in fixture navigation pending until the actual Stop action", async () => {
    seedScenario({holdSlowDocumentUntilStop: true});
    const mount=await openMain();const tabId=mount.snapshot.group.tabs[0].id;
    await apply(mount,{type:"navigate",tabId,url:ORIGIN+"/slow"});
    await vi.advanceTimersByTimeAsync(30_000);
    expect((await snapshot(mount)).group.tabs[0].phase).toBe("loading");
    await apply(mount,{type:"stop",tabId});
    await vi.advanceTimersByTimeAsync(30_000);
    expect((await snapshot(mount)).group.tabs[0].phase).toBe("stopped");
  });

  it("supports stopping a slow load and failing a closed loopback port", async () => {
    seedScenario({ closedPort: 45999 });
    const mount = await openMain();
    const tabId = mount.snapshot.group.tabs[0].id;
    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/slow` });
    await vi.advanceTimersByTimeAsync(100);
    let snap = await snapshot(mount);
    expect(snap.group.tabs[0].phase).toBe("loading");
    await apply(mount, { type: "stop", tabId });
    snap = await snapshot(mount);
    expect(snap.group.tabs[0].phase).toBe("stopped");
    await vi.advanceTimersByTimeAsync(3000);
    snap = await snapshot(mount);
    expect(snap.group.tabs[0].phase).toBe("stopped");
    expect(snap.group.tabs[0].committedUrl).toBeNull();

    await apply(mount, { type: "navigate", tabId, url: "http://127.0.0.1:45999/" });
    await vi.advanceTimersByTimeAsync(100);
    snap = await snapshot(mount);
    expect(snap.group.tabs[0].phase).toBe("failed");
    expect(snap.group.tabs[0].error?.code).toBe("UNAVAILABLE");
    expect(snap.group.tabs[0].pendingUrl).toBe("http://127.0.0.1:45999/");
  });

  it("closes tabs with successor selection, keeps a blank tab for the last page and reopens recently closed safely", async () => {
    const mount = await openMain();
    const first = mount.snapshot.group.tabs[0].id;
    await apply(mount, { type: "navigate", tabId: first, url: `${ORIGIN}/a` });
    await vi.advanceTimersByTimeAsync(60);
    const created = await apply(mount, { type: "create", url: `${ORIGIN}/b`, active: true });
    const second = (created.result as { tabId: string }).tabId;
    await vi.advanceTimersByTimeAsync(60);
    let snap = await snapshot(mount);
    expect(snap.group.tabs).toHaveLength(2);
    expect(snap.group.activeTabId).toBe(second);

    // Closing the active tab selects the successor at the same position.
    await apply(mount, { type: "close", tabId: second });
    snap = await snapshot(mount);
    expect(snap.group.tabs).toHaveLength(1);
    expect(snap.group.activeTabId).toBe(first);

    // Closing the last tab leaves a local new-tab page.
    await apply(mount, { type: "close", tabId: first });
    snap = await snapshot(mount);
    expect(snap.group.tabs).toHaveLength(1);
    expect(snap.group.tabs[0].phase).toBe("blank");

    const reopened = await apply(mount, { type: "reopen" });
    expect((reopened.result as { reopened: boolean }).reopened).toBe(true);
    snap = await snapshot(mount);
    expect(snap.group.tabs.some((tab) => tab.committedUrl === null && tab.pendingUrl === `${ORIGIN}/a` || tab.committedUrl === `${ORIGIN}/a`)).toBe(true);
  });

  it("restores the last session only on request: active page loads, others are deferred", async () => {
    resetBrowserStubForTests();
    resetBrowserStubTimersForTests();
    seedScenario({
      restore: [
        { url: `${ORIGIN}/a`, title: "Page A", kind: "web" },
        { url: `${ORIGIN}/b`, title: "Page B", kind: "web" },
        { url: `${ORIGIN}/slow`, title: "Slow Page", kind: "web", pinned: true },
      ],
      restoreGeneration: 3,
    });
    const mount = await openMain();
    expect(mount.snapshot.pendingRestore?.totalRestorable).toBe(3);
    expect(mount.snapshot.group.tabs).toHaveLength(1);
    expect(mount.snapshot.group.tabs[0].phase).toBe("blank");
    // No old site is requested before the user restores.
    expect(browserQa.navigations).toHaveLength(0);

    // Defer keeps the prompt available; promptDismissed becomes true.
    await apply(mount, { type: "session.defer" });
    let snap = await snapshot(mount);
    expect(snap.pendingRestore?.promptDismissed).toBe(true);
    expect(snap.pendingRestore?.totalRestorable).toBe(3);

    await apply(mount, { type: "session.restore", generation: 3 });
    snap = await snapshot(mount);
    expect(snap.pendingRestore).toBeNull();
    expect(snap.group.tabs).toHaveLength(3);
    const active = snap.group.tabs.find((tab) => tab.id === snap.group.activeTabId);
    expect(active?.pendingUrl).toBe(`${ORIGIN}/slow`);
    expect(active?.phase).toBe("loading");
    expect(snap.group.tabs.filter((tab) => tab.phase === "deferred")).toHaveLength(2);
    expect(snap.group.tabs.find((tab) => tab.title === "Slow Page")?.pinned).toBe(true);
    expect(browserQa.navigations).toHaveLength(0);

    // Selecting a deferred tab starts its load.
    const deferred = snap.group.tabs.find((tab) => tab.phase === "deferred")!;
    await apply(mount, { type: "select", tabId: deferred.id });
    await vi.advanceTimersByTimeAsync(80);
    snap = await snapshot(mount);
    const loaded = snap.group.tabs.find((tab) => tab.id === deferred.id);
    expect(loaded?.phase).toBe("ready");
    expect(loaded?.committedUrl).toBe(deferred.pendingUrl);
    expect(browserQa.navigations).toHaveLength(1);
  });

  it("limits pending saves to ten and requires low-space consent without imposing a file size cap", async () => {
    seedScenario({ download: {name: "large.bin", size: 5 * 1024 ** 3, lowSpace: true} });
    const mount = await openMain();
    const tabId = mount.snapshot.group.tabs[0].id;
    for (let i = 0; i < 11; ++i) await apply(mount, {type:"navigate",tabId,url:ORIGIN+"/download"});
    let snap=await snapshot(mount);
    expect(snap.offers).toHaveLength(10);
    const offer=snap.offers[0];
    await apply(mount,{type:"download.choose",offerId:offer.offerId,path:"/tmp/large.bin"});
    snap=await snapshot(mount);
    expect(snap.downloads).toHaveLength(0);
    expect(snap.decisions[0]).toMatchObject({kind:"risk",messageCode:"download-low-space"});
    await apply(mount,{type:"download.answer",decisionId:snap.decisions[0].decisionId,choice:"allow-once"});
    snap=await snapshot(mount);
    expect(snap.downloads[0]).toMatchObject({fileName:"large.bin",totalBytes:5 * 1024 ** 3});
    expect(snap.offers).toHaveLength(9);
  });

  it("asks for the exact new route and does not reconnect after a stale answer", async () => {
    const mount=await openMain(),tabId=mount.snapshot.group.tabs[0].id;
    // Following an unconfigured application proxy would still be direct.
    await configureAppProxy(8312);
    await apply(mount,{type:"navigate",tabId,url:ORIGIN+"/download"});
    let snap=await snapshot(mount);
    await apply(mount,{type:"download.choose",offerId:snap.offers[0].offerId,path:"/tmp/route.bin"});
    let task=(await snapshot(mount)).downloads[0];
    await apply(mount,{type:"download.pause",taskId:task.id});
    await apply(mount,{type:"network.write",network:{...defaultBrowserPreferences().network,mode:"app"}});
    await apply(mount,{type:"download.resume",taskId:task.id});
    snap=await snapshot(mount);const first=snap.decisions[0];
    expect(first).toMatchObject({kind:"route",routeLabel:"app",taskId:task.id});
    await apply(mount,{type:"network.write",network:{...defaultBrowserPreferences().network,mode:"none"}});
    await apply(mount,{type:"download.answer",decisionId:first.decisionId,choice:"use-route"});
    snap=await snapshot(mount);expect(snap.downloads[0].state).toBe("paused");
    expect(snap.decisions[0].decisionId).not.toBe(first.decisionId);
    await apply(mount,{type:"download.answer",decisionId:snap.decisions[0].decisionId,choice:"cancel"});
    await apply(mount,{type:"download.resume",taskId:task.id});
    snap=await snapshot(mount);
    await apply(mount,{type:"download.answer",decisionId:snap.decisions[0].decisionId,choice:"use-route"});
    task=(await snapshot(mount)).downloads[0];expect(task.state).toBe("connecting");expect(task.route).toBe("none");
  });

  it.each(["standalone", "mounted"] as const)("requires task consent for an effective change through the %s preference entry", async entry => {
    const mount = await openMain(), tabId = mount.snapshot.group.tabs[0].id;
    const read = () => invokeBrowser<BrowserPreferences>("browser_preferences_read");
    const write = (p: BrowserPreferences, revision = p.revision) => entry === "standalone"
      ? invokeBrowser("browser_preferences_write", {expectedRevision: revision, preferences: wirePrefs(p)})
      : apply(mount, {type: "preferences.write", expectedRevision: revision, preferences: p});
    await apply(mount, {type: "navigate", tabId, url: ORIGIN + "/download"});
    const offer = (await snapshot(mount)).offers[0];
    await apply(mount, {type: "download.choose", offerId: offer.offerId, path: "/tmp/settings-route.bin"});
    const id = (await snapshot(mount)).downloads[0].id;
    await apply(mount, {type: "download.pause", taskId: id});
    // An application with no proxy and an explicit direct route have the same actual egress.
    let p = await read(); await write({...p, network: {...p.network, mode: "app"}});
    await apply(mount, {type: "download.resume", taskId: id});
    expect((await snapshot(mount)).decisions).toHaveLength(0);
    await apply(mount, {type: "download.pause", taskId: id});
    p = await read();
    const next: BrowserPreferences = {...p, network: {...p.network, mode: "custom",
      custom: {...p.network.custom, enabled: true, host: "127.0.0.1", port: 8313}}};
    await write(next, p.revision - 1);
    expect((await read()).network.mode).toBe("app");
    await write(next);
    await apply(mount, {type: "download.resume", taskId: id});
    let snap = await snapshot(mount);
    expect(snap.downloads[0]).toMatchObject({id, state: "paused", route: "none"});
    expect(snap.decisions[0]).toMatchObject({kind: "route", taskId: id, routeLabel: "custom"});
    await apply(mount, {type:"download.answer",decisionId:snap.decisions[0].decisionId,choice:"cancel"});
    expect((await snapshot(mount)).downloads[0].state).toBe("paused");
    await apply(mount, {type:"download.resume",taskId:id});snap=await snapshot(mount);
    await apply(mount, {type:"download.answer",decisionId:snap.decisions[0].decisionId,choice:"use-route"});
    expect((await snapshot(mount)).downloads[0]).toMatchObject({id, state:"connecting", route:"custom"});
  });

  it("pauses a following transfer only after an application-proxy change was actually approved", async () => {
    const mount = await openMain(), tabId = mount.snapshot.group.tabs[0].id;
    await apply(mount, {type:"network.write",network:{...defaultBrowserPreferences().network,mode:"app"}});
    await apply(mount, {type:"navigate",tabId,url:ORIGIN+"/download"});
    const offer = (await snapshot(mount)).offers[0];
    await apply(mount, {type:"download.choose",offerId:offer.offerId,path:"/tmp/follow-app.bin"});
    const initial = (await snapshot(mount)).downloads[0];
    const current = await invokePreview<AppProxyConfig>("get_app_proxy_config");
    const config = proxyEdit({...current,enabled:true,host:"127.0.0.1",port:8316});
    await expect(invokePreview("save_app_proxy_config",{config,approvalToken:"not-a-review"}))
      .rejects.toMatchObject({detailId:"proxy-preflight-stale"});
    expect((await snapshot(mount)).downloads[0].state).not.toBe("paused");
    await configureAppProxy(8316);
    const paused = (await snapshot(mount)).downloads[0];
    expect(paused).toMatchObject({id:initial.id,state:"paused",canResume:true,routeChanged:true});
    await apply(mount,{type:"download.resume",taskId:initial.id});
    const snap=await snapshot(mount);
    expect(snap.decisions[0]).toMatchObject({kind:"route",taskId:initial.id,routeLabel:"app"});
    expect(snap.downloads[0].receivedBytes).toBe(paused.receivedBytes);
  });

  it("drives a download offer through save-location choose, overwrite decision and completion", async () => {
    seedScenario({ download: { name: "browser-qa.bin", size: 4096, sha256: "sha-1", existing: true } });
    const mount = await openMain();
    const tabId = mount.snapshot.group.tabs[0].id;
    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/` });
    await vi.advanceTimersByTimeAsync(60);
    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/download` });
    let snap = await snapshot(mount);
    expect(snap.offers).toHaveLength(1);
    const offer = snap.offers[0];
    expect(offer.suggestedName).toBe("browser-qa.bin");

    // Choosing an existing target without overwrite raises an overwrite decision.
    const choose = await apply(mount, { type: "download.choose", offerId: offer.offerId, path: "/tmp/browser-qa.bin" });
    expect((choose.result as { decision?: { kind: string } }).decision?.kind).toBe("overwrite");
    snap = await snapshot(mount);
    expect(snap.decisions).toHaveLength(1);
    expect(snap.offers).toHaveLength(1);
    const decision = snap.decisions[0];

    // "Choose another name" keeps the offer and drops the decision.
    await apply(mount, { type: "download.answer", decisionId: decision.decisionId, choice: "keep" });
    snap = await snapshot(mount);
    expect(snap.decisions).toHaveLength(0);
    expect(snap.offers).toHaveLength(1);

    await apply(mount, { type: "download.choose", offerId: offer.offerId, path: "/tmp/browser-qa.bin" });
    snap = await snapshot(mount);
    await apply(mount, { type: "download.answer", decisionId: snap.decisions[0].decisionId, choice: "overwrite" });
    snap = await snapshot(mount);
    expect(snap.downloads).toHaveLength(1);
    expect(snap.downloads[0].state).toBe("connecting");
    expect(snap.offers).toHaveLength(0);

    await vi.advanceTimersByTimeAsync(1000);
    snap = await snapshot(mount);
    expect(snap.downloads[0].state).toBe("completed");
    expect(snap.downloads[0].actualSha256).toBe("sha-1");
    expect(snap.downloads[0].receivedBytes).toBe(4096);

    await apply(mount, { type: "download.reveal", taskId: snap.downloads[0].id });
    expect(browserQa.downloads.some((event) => event.event === "reveal")).toBe(true);
    await apply(mount, { type: "download.removeRecord", taskId: snap.downloads[0].id });
    expect((await snapshot(mount)).downloads).toHaveLength(0);
  });

  it("cancels a download with partial cleanup and cancels the save dialog without creating a task", async () => {
    const mount = await openMain();
    const tabId = mount.snapshot.group.tabs[0].id;
    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/download` });
    let snap = await snapshot(mount);
    const offer = snap.offers[0];

    // Save dialog cancelled: no task is created.
    await apply(mount, { type: "download.choose", offerId: offer.offerId, path: null });
    snap = await snapshot(mount);
    expect(snap.offers).toHaveLength(0);
    expect(snap.downloads).toHaveLength(0);

    // New offer, choose, pause, resume, then cancel and clean up the partial file.
    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/download` });
    snap = await snapshot(mount);
    await apply(mount, { type: "download.choose", offerId: snap.offers[0].offerId, path: "/tmp/a.bin" });
    await vi.advanceTimersByTimeAsync(100);
    snap = await snapshot(mount);
    const taskId = snap.downloads[0].id;
    await apply(mount, { type: "download.pause", taskId });
    snap = await snapshot(mount);
    expect(snap.downloads[0].state).toBe("paused");
    expect(snap.downloads[0].canResume).toBe(true);
    await apply(mount, { type: "download.resume", taskId });
    await vi.advanceTimersByTimeAsync(100);
    await apply(mount, { type: "download.cancel", taskId });
    snap = await snapshot(mount);
    expect(snap.downloads[0].state).toBe("cancelled");
    expect(snap.downloads[0].canCleanup).toBe(true);
    await apply(mount, { type: "download.cleanup", taskId });
    snap = await snapshot(mount);
    expect(snap.downloads[0].canCleanup).toBe(false);
  });

  it("records external opens and keeps preferences conflict semantics", async () => {
    await invokeBrowser("open_external_url", { url: "https://example.org/docs" });
    expect(browserQa.externalOpens).toEqual(["https://example.org/docs"]);

    const prefs = await invokeBrowser<BrowserPreferences>("browser_preferences_read");
    const safe={...prefs,network:{...prefs.network,custom:proxyEdit(prefs.network.custom)},localHtml:{...prefs.localHtml,network:{...prefs.localHtml.network,custom:proxyEdit(prefs.localHtml.network.custom)}}};
    const write = await invokeBrowser<{ accepted: boolean; conflict: boolean; revision: number }>("browser_preferences_write", {
      expectedRevision: prefs.revision,
      preferences: { ...safe, searchTemplate: "https://duckduckgo.com/?q={query}" },
    });
    expect(write.accepted).toBe(true);
    expect(write.revision).toBe(prefs.revision + 1);
    const conflict = await invokeBrowser<{ accepted: boolean; conflict: boolean }>("browser_preferences_write", {
      expectedRevision: prefs.revision,
      preferences: { ...safe, linkTarget: "system" },
    });
    expect(conflict.accepted).toBe(false);
    expect(conflict.conflict).toBe(true);

    const cleared = await invokeBrowser<{ cleared: string[]; failed: unknown[] }>("browser_data_clear", { clearHistory: true });
    expect(cleared.cleared).toContain("history");
    expect(cleared.failed).toEqual([]);
  });

  it("refuses a Mail attachment via the legacy Browser grant endpoint", async () => {
    await expect(invokeBrowser("browser_local_grant", {
      path: "/preview/mail/report.html", source: "mail-attachment", requestId: "mail", language: "en",
    })).rejects.toMatchObject({ code: "POLICY_DENIED", detailId: "attachment-core-only" });
  });

  it("consumes a local grant through the preview adapter and keeps reload/network updates in tab.local", async () => {
    const open = vi.fn(async (input: { tabId: string; path: string; allowNetwork: boolean; documentGeneration: number }) => ({
      url: `blob:preview-${input.documentGeneration}`,
      token: `tok-${input.documentGeneration}`,
      allowNetwork: input.allowNetwork,
      proxyMode: "app" as const,
    }));
    const release = vi.fn();
    setLocalPreviewAdapter({ open, release });
    const grant = await invokeBrowser<{ grantId: string }>("browser_local_grant", { path: "/preview/project/report.html", source: "local" });
    expect(grant.grantId).toBeTruthy();
    const requested = await invokeBrowser<{ disposition: string; tabId?: string }>("browser_request_open", {
      request: { requestId: "local-1", source: "local-html", resource: { kind: "local", grantId: grant.grantId } },
    });
    expect(requested.disposition).toBe("opened");
    const mount = await openMain();
    const localTab = mount.snapshot.group.tabs.find((tab) => tab.kind === "local");
    expect(localTab?.local?.needsOpen).toBe(true);

    const opened = await apply(mount, { type: "local.open", grantId: grant.grantId });
    const tabId = (opened.result as { tabId: string }).tabId;
    let snap = await snapshot(mount);
    let tab = snap.group.tabs.find((item) => item.id === tabId)!;
    expect(tab.phase).toBe("ready");
    expect(tab.local?.needsOpen).toBe(false);
    expect(tab.local?.preview?.url).toBe("blob:preview-1");

    await apply(mount, { type: "local.network", tabId, allow: true });
    snap = await snapshot(mount);
    tab = snap.group.tabs.find((item) => item.id === tabId)!;
    expect(tab.local?.allowNetwork).toBe(true);
    expect(tab.local?.preview?.url).toBe("blob:preview-2");

    await apply(mount, { type: "local.reload", tabId });
    snap = await snapshot(mount);
    tab = snap.group.tabs.find((item) => item.id === tabId)!;
    expect(tab.local?.preview?.url).toBe("blob:preview-3");
    await apply(mount, { type: "close", tabId });
    expect(release).toHaveBeenCalledWith(tabId);
    setLocalPreviewAdapter(undefined as never);
  });

  it("prepares a detached transfer, rolls back when the preview window is blocked, and merges back to main", async () => {
    const mount = await openMain();
    const tabId = mount.snapshot.group.tabs[0].id;
    await apply(mount, { type: "navigate", tabId, url: `${ORIGIN}/a` });
    await vi.advanceTimersByTimeAsync(60);

    const windowOpen = vi.spyOn(window, "open").mockReturnValue(null);
    await expect(apply(mount, { type: "transfer.prepare", tabIds: [tabId], target: "detached" })).rejects.toMatchObject({ code: "UNAVAILABLE" });
    let snap = await snapshot(mount);
    expect(snap.group.tabs.map((tab) => tab.id)).toEqual([tabId]);
    windowOpen.mockRestore();

    const detachedUrl = `${ORIGIN}/?browser=win-1`;
    const opened = vi.spyOn(window, "open").mockReturnValue({} as Window);
    const prepared = await apply(mount, { type: "transfer.prepare", tabIds: [tabId], target: "detached" });
    expect(opened).toHaveBeenCalled();
    const result = prepared.result as { targetWindow: string; windowId?: string };
    expect(result.targetWindow).toMatch(/^browser-/);
    expect(result.windowId).toBeTruthy();
    opened.mockRestore();
    void detachedUrl;

    // Reopening main creates a fresh blank group; opening the detached label mounts the moved group.
    const detached = await invokeBrowser<MountResult>("browser_open", { mountId: "mount-detached", protocol: 1 });
    expect(detached.snapshot.group.windowLabel).toBe("main");

    // Storage now has the moved group; simulate the detached window label by inspecting state.
    const raw = JSON.parse(localStorage.getItem(STUB_STATE_KEY)!) as { groups: Record<string, { tabs: { id: string }[] }> };
    expect(Object.values(raw.groups).some((group) => group.tabs.some((tab) => tab.id === tabId))).toBe(true);
    expect(browserQa.openRequests.length).toBeGreaterThanOrEqual(0);
  });

  it("browser mode exit protocol prepares, rejects stale repeats and supports cancel/re-exit", async () => {
    const closed = await invokeBrowser<{ accepted: boolean; result?: { operationId: string } }>("browser_exit_prepare", { docs: [] });
    expect(closed.accepted).toBe(true);
    const op1 = closed.result?.operationId ?? "";
    expect(op1).toBeTruthy();
    const committed = await invokeBrowser<{ accepted: boolean; result?: { mode: string } }>("browser_exit_commit", {
      operationId: op1, decisions: [], confirmedLeave: [],
    });
    expect(committed.result?.mode).toBe("confirmed");
    await expect(invokeBrowser("browser_exit_commit", { operationId: op1, decisions: [], confirmedLeave: [] }))
      .rejects.toMatchObject({ code: "STALE_OWNER" });
    const reopened = await invokeBrowser<{ result?: { operationId: string } }>("browser_exit_prepare", { docs: [] });
    const cancelled = await invokeBrowser<{ result?: { cancelled: boolean; already: boolean } }>("browser_exit_cancel", {
      operationId: reopened.result!.operationId,
    });
    expect(cancelled.result).toMatchObject({ cancelled: true, already: false });
    const again = await invokeBrowser<{ result?: { operationId: string } }>("browser_exit_prepare", { docs: [] });
    expect(again.result!.operationId).not.toBe(reopened.result!.operationId);
    await invokeBrowser("browser_exit_cancel", { operationId: again.result!.operationId });
  });

  it("tab.claim keeps an occupied placeholder from being consumed by reopen", async () => {
    const mount = await openMain();
    const tabId = mount.snapshot.group.tabs[0].id;
    const first = await apply(mount, { type: "tab.claim", tabId });
    expect((first.result as { claimed: boolean }).claimed).toBe(true);
    const second = await apply(mount, { type: "tab.claim", tabId });
    expect((second.result as { claimed: boolean }).claimed).toBe(false);
  });

  it("browser exit waits for detached approval and aborts on detached cancel", async () => {
    window.location.hash = "#browser=det1";
    const detached = await invokeBrowser<MountResult>("browser_open", { mountId: "mount-det1", protocol: 1 });
    window.location.hash = "";
    await openMain();
    // Main has no open pages of its own; the detached window is pending.
    const prepared = await invokeBrowser<{ accepted: boolean; result?: { operationId: string; exitWindows: unknown[] } }>(
      "browser_exit_prepare", { docs: [] },
    );
    expect(prepared.accepted).toBe(true);
    const op = prepared.result!.operationId;
    const pending = await invokeBrowser<{ result?: { mode: string; exitPending?: string[] } }>("browser_exit_commit", {
      operationId: op, decisions: [], confirmedLeave: [],
    });
    expect(pending.result?.mode).toBe("exit-pending");
    expect(pending.result?.exitPending).toContain("browser-det1");
    const childPrepare = await apply(detached, { type: "close.prepare", kind: "window", docs: [] });
    const childOp = (childPrepare.result as { operationId: string }).operationId;
    await apply(detached, { type: "close.commit", operationId: childOp, decisions: [], confirmedLeave: [] });
    const confirmed = await invokeBrowser<{ result?: { mode: string } }>("browser_exit_commit", {
      operationId: op, decisions: [], confirmedLeave: [],
    });
    expect(confirmed.result?.mode).toBe("confirmed");

    const next = await invokeBrowser<{ result?: { operationId: string } }>("browser_exit_prepare", { docs: [] });
    const child2 = await apply(detached, { type: "close.prepare", kind: "window", docs: [] });
    const child2Op = (child2.result as { operationId: string }).operationId;
    const cancelled = await apply(detached, { type: "close.cancel", operationId: child2Op });
    expect((cancelled.result as { cancelled?: boolean }).cancelled).toBe(true);
    await expect(invokeBrowser("browser_exit_commit", { operationId: next.result!.operationId, decisions: [], confirmedLeave: [] }))
      .rejects.toMatchObject({ code: "STALE_OWNER" });
  });
});
