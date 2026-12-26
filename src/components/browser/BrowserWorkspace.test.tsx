import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { BrowserWorkspace } from "./BrowserWorkspace";
import { BrowserCloseDialog } from "./BrowserCloseDialog";
import { BrowserLeaveConfirmDialog } from "./BrowserLeaveConfirmDialog";
import { resetBrowserOfferPromptsForTests } from "./BrowserDialogs";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";
import { resetBrowserStubForTests, STUB_STATE_KEY } from "../../stubs/commands/browserStubState";
import { resetBrowserStubTimersForTests } from "../../stubs/commands/browser";
import { browserQa } from "../../stubs/commands/browserStubState";
import { BROWSER_QA_SCENARIO_KEY } from "../../lib/browser/stubPage";

vi.mock("../../lib/ipc/browserIdentity", async (importOriginal) => {
  const actual=await importOriginal<typeof import("../../lib/ipc/browserIdentity")>();
  const call=async(name:string,args:Record<string,unknown>={})=>(await import("../../stubs/commands/browser")).invokeBrowser(name,args);
  return {...actual,
    listenBrowserIdentityChanges:async(handler:(event:{revision:number})=>void)=>(await import("../../stubs/tauri-event")).listen<{revision:number}>(actual.BROWSER_IDENTITY_CHANGE_EVENT,event=>handler(event.payload)),
    browserIdentityStartup:(leaseId:string,epoch:number,dismiss=false)=>call("browser_identity_startup",{leaseId,epoch,dismiss}),
    browserDownloadDisplay:(leaseId:string,epoch:number,showCompleted?:boolean)=>call("browser_identity_download_display",{leaseId,epoch,showCompleted}),
    browserIdentityImpact:(identityId:string,operation:string)=>call("browser_identity_impact",{identityId,operation}),browserIdentityDraft:(leaseId:string,epoch:number,tabId:string,present:boolean)=>call("browser_identity_draft",{leaseId,epoch,tabId,present}),
    browserIdentityList:()=>call("browser_identity_list"),browserIdentityApply:(a:Record<string,unknown>)=>call("browser_identity_apply",{requestId:crypto.randomUUID(),...a}),browserIdentityActivate:(a:Record<string,unknown>)=>call("browser_identity_activate",a)};
});

const dialogMock = vi.hoisted(() => ({ selectSaveFilePath: vi.fn() }));

vi.mock("../../lib/ipc/files", () => ({
  selectSaveFilePath: dialogMock.selectSaveFilePath,
}));

vi.mock("./local/LocalHtmlPane", () => ({
  LocalHtmlPane: ({ tab }: { tab: { local?: { name?: string } } }) => (
    <div data-testid="local-html-pane-stub">{tab.local?.name}</div>
  ),
}));

vi.mock("./local/LocalHtmlPendingPanel", () => ({
  LocalHtmlPendingPanel: () => null,
}));

vi.mock("../../lib/ipc/browser", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc/browser")>();
  // Import the stub lazily inside each call: the stub itself imports the
  // canonical IPC module, so resolving it inside this factory would deadlock.
  const stubCall = async (name: string, args: Record<string, unknown>) => {
    const stub = await import("../../stubs/commands/browser");
    return stub.invokeBrowser(name, args);
  };
  const listenStub = async (eventName: string, handler: (payload: unknown) => void) => {
    const events = await import("../../stubs/tauri-event");
    return events.listen(eventName, (event) => handler(event.payload as unknown));
  };
  return {
    ...actual,
    browserOpen: (args: Record<string, unknown>) => stubCall("browser_open", args),
    browserApply: (args: Record<string, unknown>) => stubCall("browser_apply", args),
    browserSnapshot: (leaseId: string, epoch: number) => stubCall("browser_snapshot", { leaseId, epoch }),
    browserRelease: (leaseId: string, epoch: number) => stubCall("browser_release", { leaseId, epoch }),
    browserRequestOpen: (request: unknown) => stubCall("browser_request_open", { request }),
    browserLocalGrant: (args: Record<string, unknown>) => stubCall("browser_local_grant", args),
    browserPreferencesRead: () => stubCall("browser_preferences_read", {}),
    browserPreferencesWrite: (expectedRevision: number, preferences: unknown) =>
      stubCall("browser_preferences_write", { expectedRevision, preferences }),
    listenBrowserChanges: (handler: (change: unknown) => void) => listenStub(actual.BROWSER_CHANGE_EVENT, handler),
    listenBrowserOpenRequests: (handler: (event: unknown) => void) => listenStub(actual.BROWSER_OPEN_REQUEST_EVENT, handler),
    listenBrowserPreferences: (handler: (event: { revision: number }) => void) =>
      listenStub(actual.BROWSER_PREFERENCES_EVENT, (payload) => handler(payload as { revision: number })),
  };
});

const ORIGIN = "http://127.0.0.1:41234";

function seedScenario(extra: Record<string, unknown> = {}): void {
  localStorage.setItem(BROWSER_QA_SCENARIO_KEY, JSON.stringify({
    version: 1,
    origin: ORIGIN,
    nonce: "nonce-1",
    download: { name: "browser-qa.bin", size: 4096, sha256: "sha-1" },
    pages: {
      "/": { title: "Browser QA Home", heading: "Browser QA Home", testid: "browser-site-home" },
      "/a": { title: "Page A", heading: "Page A", testid: "browser-site-page-a" },
      "/b": { title: "Page B", heading: "Page B", testid: "browser-site-page-b" },
    },
    ...extra,
  }));
}

function renderWorkspace() {
  const host = document.createElement("div");
  host.setAttribute("data-testid", "browser-tab-strip-host");
  document.body.appendChild(host);
  const view = render(<><BrowserWorkspace tabStripHost={host} /><BrowserCloseDialog /><BrowserLeaveConfirmDialog /></>);
  return { host, view };
}

async function ready(host: HTMLElement) {
  await waitFor(() => expect(screen.getByTestId("browser-workspace")).toBeInTheDocument());
  await waitFor(() => expect(host.querySelector('[data-testid="browser-tab-strip"]')).toBeTruthy());
}

async function submitAddress(value: string, key: "Enter" | "Escape" = "Enter") {
  const input = screen.getByTestId("browser-address");
  fireEvent.focus(input);
  fireEvent.change(input, { target: { value } });
  fireEvent.keyDown(input, { key });
  return input;
}

describe("BrowserWorkspace (main window, browser preview)", () => {
  beforeEach(() => {
    resetBrowserStoreForTests();
    resetBrowserStubForTests();
    resetBrowserStubTimersForTests();
    resetBrowserOfferPromptsForTests();
    localStorage.removeItem(STUB_STATE_KEY);
    seedScenario();
    dialogMock.selectSaveFilePath.mockReset();
  });

  afterEach(() => {
    cleanup();
    resetBrowserStoreForTests();
    resetBrowserStubTimersForTests();
    resetBrowserStubForTests();
    resetBrowserOfferPromptsForTests();
    document.body.innerHTML = "";
  });

  it("explains that a preview cannot provide a private engine without opening a regular substitute",async()=>{
    const {host}=renderWorkspace();await ready(host);
    fireEvent.click(screen.getByTestId("browser-identity"));
    fireEvent.click(await screen.findByTestId("browser-private-new"));
    expect(await screen.findByTestId("browser-private-unavailable")).toHaveTextContent(/isolated desktop browser engine/i);
    expect(useBrowserStore.getState().identityBinding?.context.kind).toBe("regular");
    expect(screen.queryByTestId("browser-private-badge")).toBeNull();
  });
  it("starts a fresh workspace with a Core-provided ordinary identity chooser and safe cancel",async()=>{
    const {loadState,saveState}=await import("../../stubs/commands/browserStubState");const saved=loadState();saved.startupMode="chooseIdentity";saveState(saved);
    const {host}=renderWorkspace();await ready(host);await screen.findByTestId("browser-startup-dialog");expect(screen.getByTestId("browser-startup-option")).toHaveTextContent("Default");
    fireEvent.click(screen.getByTestId("browser-startup-cancel"));await waitFor(()=>expect(screen.queryByTestId("browser-startup-dialog")).not.toBeInTheDocument());
    expect(screen.getByTestId("browser-identity")).toHaveTextContent("Default");expect(browserQa.navigations).toHaveLength(0);
  });
  it("copies a selected display setting using the real downloads panel and toolbar create button",async()=>{
    const {host}=renderWorkspace();await ready(host);
    await waitFor(()=>expect(screen.getByTestId("browser-identity")).toHaveTextContent("Default"));
    fireEvent.click(screen.getByTestId("browser-downloads"));const show=await screen.findByTestId("browser-download-show-completed");expect(show).toBeChecked();
    fireEvent.click(show);await waitFor(()=>expect(show).not.toBeChecked());fireEvent.click(screen.getByTestId("browser-panel-close"));
    fireEvent.click(screen.getByTestId("browser-identity"));fireEvent.change(screen.getByTestId("browser-identity-name"),{target:{value:"Copy UI"}});
    const option=screen.getAllByTestId("browser-copy-category").find(el=>el.getAttribute("data-category")==="downloads")!;expect(option).not.toBeChecked();fireEvent.click(option);expect(option).toBeChecked();
    fireEvent.click(screen.getByTestId("browser-identity-create"));fireEvent.click(await screen.findByTestId("browser-identity-option"));
    await waitFor(()=>expect(screen.getByTestId("browser-identity")).toHaveTextContent("Copy UI"));fireEvent.click(screen.getByTestId("browser-downloads"));
    await waitFor(()=>expect(screen.getByTestId("browser-download-show-completed")).not.toBeChecked());
  });

  it("reviews, cancels, disables, re-enables and deletes an unused identity from the same toolbar", async()=>{
    const {host}=renderWorkspace();await ready(host);await waitFor(()=>expect(screen.getByTestId("browser-identity")).toHaveTextContent("Default"));
    fireEvent.click(screen.getByTestId("browser-identity"));
    fireEvent.change(screen.getByTestId("browser-identity-name"),{target:{value:"Review QA"}});fireEvent.click(screen.getByTestId("browser-identity-create"));
    const option=await screen.findByTestId("browser-identity-option");const id=useBrowserStore.getState().identityDirectory!.identities.find(x=>x.name==="Review QA")!.id;
    fireEvent.click(screen.getByTestId("browser-identity-management").querySelector("summary")!);
    fireEvent.change(screen.getByTestId("browser-manage-target"),{target:{value:id}});
    fireEvent.click(screen.getByTestId("browser-manage-disable"));
    await screen.findByRole("alertdialog");expect(option).toBeEnabled();fireEvent.click(screen.getByTestId("browser-manage-cancel"));expect(option).toBeEnabled();
    fireEvent.click(screen.getByTestId("browser-manage-disable"));fireEvent.click(await screen.findByTestId("browser-manage-confirm"));
    await waitFor(()=>expect(option).toBeDisabled());fireEvent.click(screen.getByTestId("browser-manage-enable"));await waitFor(()=>expect(option).toBeEnabled());
    fireEvent.click(screen.getByTestId("browser-manage-delete"));fireEvent.click(await screen.findByTestId("browser-manage-confirm"));
    await waitFor(()=>expect(screen.queryByTestId("browser-identity-option")).not.toBeInTheDocument());expect(screen.getByTestId("browser-identity-current")).toHaveTextContent("Default");
  });

  it("uses the avatar keyboard entry, ignores composition, switches a focused option and cancels only the inner review",async()=>{
    const {host}=renderWorkspace();await ready(host);const u=userEvent.setup();
    const trigger=screen.getByTestId("browser-identity");await waitFor(()=>expect(trigger).toBeEnabled());
    trigger.focus();await u.keyboard(" ");const current=await screen.findByTestId("browser-identity-current");expect(current).toHaveFocus();
    await u.type(screen.getByTestId("browser-identity-name"),"Keyboard Work");await u.click(screen.getByTestId("browser-identity-create"));
    const opt=await screen.findByTestId("browser-identity-option");current.focus();await u.keyboard("{ArrowDown}");expect(opt).toHaveFocus();
    const ignored=new KeyboardEvent("keydown",{key:"Enter",bubbles:true,cancelable:true,isComposing:true});expect(opt.dispatchEvent(ignored)).toBe(false);expect(screen.getByTestId("browser-identity-dialog")).toBeVisible();
    await u.keyboard("{Escape}");expect(trigger).toHaveFocus();
    await u.keyboard("{Enter}");await u.keyboard("{ArrowDown}{Enter}");await waitFor(()=>expect(trigger).toHaveAccessibleName(/Keyboard Work/));
    await u.click(trigger);await u.click(screen.getByTestId("browser-identity-management").querySelector("summary")!);
    const id=useBrowserStore.getState().identityDirectory!.identities.find(x=>x.name==="Keyboard Work")!.id;
    await u.selectOptions(screen.getByTestId("browser-manage-target"),id);const disable=screen.getByTestId("browser-manage-disable");await u.click(disable);
    await screen.findByTestId("browser-manage-review");expect(screen.getByTestId("browser-manage-cancel")).toHaveFocus();
    await u.keyboard("{Escape}");expect(screen.queryByTestId("browser-manage-review")).toBeNull();expect(screen.getByTestId("browser-identity-dialog")).toBeVisible();expect(disable).toHaveFocus();
  });

  it("opens an asynchronously prepared destructive review with Cancel enabled and keeps its parent intact", async () => {
    const {host} = renderWorkspace(); await ready(host);
    const u = userEvent.setup();
    await u.click(screen.getByTestId("browser-identity"));
    await u.type(screen.getByTestId("browser-identity-name"), "Pending review");
    await u.click(screen.getByTestId("browser-identity-create"));
    const option = await screen.findByTestId("browser-identity-option");
    await u.click(screen.getByTestId("browser-identity-management").querySelector("summary")!);
    const id = useBrowserStore.getState().identityDirectory!.identities.find(x => x.name === "Pending review")!.id;
    await u.selectOptions(screen.getByTestId("browser-manage-target"), id);
    const ipc = await import("../../lib/ipc/browserIdentity");
    const original = ipc.browserIdentityImpact;
    let resolve!: () => void;
    const gate = new Promise<void>(done => { resolve = done; });
    const impact = vi.spyOn(ipc, "browserIdentityImpact").mockImplementationOnce(async (...args) => {
      await gate; return original(...args);
    });
    try {
      const disable = screen.getByTestId("browser-manage-disable");
      await u.click(disable);
      expect(disable).toBeDisabled();
      expect(screen.queryByRole("alertdialog")).toBeNull();
      expect(impact).toHaveBeenCalledExactlyOnceWith(id, "disable");
      await act(async () => { resolve(); await gate; });
      const review = await screen.findByRole("alertdialog");
      const cancel = within(review).getByTestId("browser-manage-cancel");
      expect(cancel).toBeEnabled(); expect(cancel).toHaveFocus();
      await u.keyboard("{Shift>}{Tab}{/Shift}");
      expect(within(review).getByTestId("browser-manage-confirm")).toHaveFocus();
      await u.keyboard("{Tab}"); expect(cancel).toHaveFocus();
      await u.keyboard("{Escape}");
      expect(screen.queryByRole("alertdialog")).toBeNull();
      expect(screen.getByTestId("browser-identity-dialog")).toBeVisible();
      expect(disable).toHaveFocus(); expect(option).toBeEnabled();
      await u.click(disable);
      const second = await screen.findByRole("alertdialog");
      expect(within(second).getByTestId("browser-manage-cancel")).toHaveFocus();
      await u.click(within(second).getByTestId("browser-manage-cancel"));
      expect(disable).toHaveFocus(); expect(option).toBeEnabled();
    } finally { impact.mockRestore(); }
  });

  it("creates an identity from the toolbar and switches back to the same original tab group", async () => {
    const {host}=renderWorkspace();
    await ready(host);
    await waitFor(()=>expect(screen.getByTestId("browser-identity")).toHaveTextContent("Default"));
    const first=useBrowserStore.getState().snapshot!.group;
    const oldLease=useBrowserStore.getState().leaseId;
    fireEvent.click(screen.getByTestId("browser-identity"));
    fireEvent.change(screen.getByTestId("browser-identity-name"),{target:{value:"Work QA"}});
    fireEvent.click(screen.getByTestId("browser-identity-create"));
    const option=await screen.findByTestId("browser-identity-option");
    fireEvent.click(option);
    await waitFor(()=>expect(screen.getByTestId("browser-identity")).toHaveTextContent("Work QA"));
    expect(useBrowserStore.getState().leaseId).not.toBe(oldLease);
    expect(useBrowserStore.getState().snapshot!.group.id).not.toBe(first.id);
    fireEvent.click(screen.getByTestId("browser-identity"));
    fireEvent.click(await screen.findByTestId("browser-identity-option"));
    await waitFor(()=>expect(screen.getByTestId("browser-identity")).toHaveTextContent("Default"));
    expect(useBrowserStore.getState().snapshot!.group).toEqual(first);
  });

  it("portals exactly one tab strip into the ControlBar host, auto-focuses the address bar and marks tabs", async () => {
    const { host } = renderWorkspace();
    await ready(host);
    expect(host.querySelectorAll('[data-testid="browser-tab-strip"]')).toHaveLength(1);
    expect(screen.getByTestId("browser-workspace").querySelector('[data-testid="browser-tab-strip"]')).toBeNull();
    const tab = within(host).getByTestId("browser-tab");
    expect(tab).toHaveAttribute("data-active", "true");
    expect(tab).toHaveAttribute("data-kind", "web");
    expect(tab).toHaveAttribute("data-pinned", "false");
    expect(within(host).getByTestId("browser-tab-title")).toHaveTextContent("New tab");
    expect(screen.getByTestId("browser-home")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByTestId("browser-address")).toHaveFocus());
    expect(screen.getByTestId("browser-address")).toHaveValue("");
    expect(screen.getByTestId("browser-search-engine")).toHaveTextContent("Bing");
    expect(screen.queryByTestId("browser-module-install-prompt")).toBeNull();
  });

  it.each(["same", "changed", "unknown", "revision-only"] as const)("handles a blank tab revision conflict with %s ownership", async (scenario) => {
    const { host } = renderWorkspace();
    await ready(host);
    const original = useBrowserStore.getState().applyBrowserAction;
    const attempts: (string | undefined)[] = [];
    useBrowserStore.setState({
      async applyBrowserAction(action, options) {
        if (action.type !== "navigate") return original(action, options);
        attempts.push(options?.requestId);
        if (scenario === "unknown") throw new Error("lost reply");
        const state = useBrowserStore.getState();
        const revision = state.revision + 1;
        // The real store refreshes the *snapshot* on a conflict. Updating only
        // its revision counter cannot prove the blank document is unchanged.
        useBrowserStore.setState({
          revision, epoch: state.epoch + Number(scenario === "changed"),
          snapshot: scenario === "revision-only" || !state.snapshot ? state.snapshot : { ...state.snapshot, revision },
        });
        return { accepted: false, revision };
      },
    });
    try {
      await act(async () => { await submitAddress(`${ORIGIN}/a`); });
      expect(attempts).toHaveLength(scenario === "same" ? 2 : 1);
      if (scenario === "same") {
        expect(attempts[0]).toBeTruthy();
        expect(attempts[1]).toBe(attempts[0]);
      }
    } finally {
      useBrowserStore.setState({ applyBrowserAction: original });
    }
  });

  it("submits addresses, navigates, shows loading/ready state and keeps a committed address after blur", async () => {
    const { host } = renderWorkspace();
    await ready(host);
    await submitAddress(`${ORIGIN}/a`);
    await waitFor(() => expect(within(host).getByTestId("browser-tab-title")).toHaveTextContent("Page A"));
    expect(screen.getByTestId("browser-site-page-a")).toBeInTheDocument();
    expect(screen.getByTestId("browser-site-heading")).toHaveTextContent("Page A");
    expect(screen.getByTestId("browser-address")).toHaveValue(`${ORIGIN}/a`);
    expect(screen.getByTestId("browser-back")).toBeDisabled();

    await submitAddress(`${ORIGIN}/b`);
    await waitFor(() => expect(screen.getByTestId("browser-site-page-b")).toBeInTheDocument());
    await waitFor(() => expect(screen.getByTestId("browser-back")).not.toBeDisabled());
    fireEvent.click(screen.getByTestId("browser-back"));
    await waitFor(() => expect(screen.getByTestId("browser-site-page-a")).toBeInTheDocument());
    expect(screen.getByTestId("browser-address")).toHaveValue(`${ORIGIN}/a`);
    expect(screen.getByTestId("browser-forward")).not.toBeDisabled();
  });

  it("rejects invalid input in place without navigating, and submits ordinary text as a search once", async () => {
    const { host } = renderWorkspace();
    await ready(host);
    const address = await submitAddress("javascript:alert(1)");
    await waitFor(() => expect(screen.getByTestId("browser-address-error")).toBeInTheDocument());
    expect(screen.getByTestId("browser-address-error")).toHaveTextContent("Only http://");
    expect(address).toHaveValue("javascript:alert(1)");
    expect(screen.getByTestId("browser-home")).toBeInTheDocument();
    expect(browserQa.navigations).toHaveLength(0);

    // IME composition Enter must not submit.
    fireEvent.change(address, { target: { value: "中文搜索" } });
    fireEvent.keyDown(address, { key: "Enter", keyCode: 229 });
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(browserQa.navigations).toHaveLength(0);

    fireEvent.change(address, { target: { value: "hello world" } });
    fireEvent.keyDown(address, { key: "Enter" });
    await waitFor(() => expect(screen.getByTestId("browser-site-search-echo")).toHaveTextContent("hello world"));
    expect(screen.getByTestId("browser-site-heading")).toHaveTextContent("Search Result");
    expect(screen.getByTestId("browser-address")).toHaveValue("https://www.bing.com/search?q=hello%20world");
  });

  it("shows local suggestions for typed text and selects them with the arrow keys without searching", async () => {
    resetBrowserStubForTests();
    resetBrowserStubTimersForTests();
    seedScenario({
      bookmarks: [{ id: "bm-1", title: "Example docs", url: "https://docs.example.org/guide", createdAt: 1 }],
    });
    const { host } = renderWorkspace();
    await ready(host);
    const input = screen.getByTestId("browser-address");
    fireEvent.change(input, { target: { value: "docs" } });
    await waitFor(() => expect(screen.getByTestId("browser-address-suggestions")).toBeInTheDocument());
    const option = await waitFor(() => screen.getByTestId("browser-address-suggestion"));
    expect(option).toHaveTextContent("Example docs");
    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(option).toHaveAttribute("data-active", "true");
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(browserQa.navigations).toHaveLength(1));
    expect(browserQa.navigations[0].url).toBe("https://docs.example.org/guide");
    expect(screen.queryByTestId("browser-address-suggestions")).toBeNull();
  });

  it("creates tabs, switches between them, and closes with Core-owned successor selection", async () => {
    const { host } = renderWorkspace();
    await ready(host);
    fireEvent.click(screen.getByTestId("browser-new-tab"));
    await waitFor(() => expect(within(host).getAllByTestId("browser-tab")).toHaveLength(2));
    let tabs = within(host).getAllByTestId("browser-tab");
    expect(tabs[1]).toHaveAttribute("data-active", "true");
    await waitFor(() => expect(screen.getByTestId("browser-address")).toHaveFocus());

    fireEvent.click(tabs[0]);
    await waitFor(() => expect(within(host).getAllByTestId("browser-tab")[0]).toHaveAttribute("data-active", "true"));
    // Middle-click closes the inactive tab without changing the active selection.
    fireEvent(within(host).getAllByTestId("browser-tab")[1], new MouseEvent("auxclick", { bubbles: true, cancelable: true, button: 1 }));
    await waitFor(() => expect(within(host).getAllByTestId("browser-tab")).toHaveLength(1));
    expect(within(host).getAllByTestId("browser-tab")[0]).toHaveAttribute("data-active", "true");

    // Context menu closes the tab through Core; the last page becomes a new-tab page.
    fireEvent.contextMenu(within(host).getAllByTestId("browser-tab")[0]);
    await waitFor(() => expect(screen.getByTestId("browser-tab-menu")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("browser-tab-menu-close"));
    await waitFor(() => expect(within(host).getAllByTestId("browser-tab")).toHaveLength(1));
    expect(within(host).getByTestId("browser-tab-title")).toHaveTextContent("New tab");
    expect(screen.getByTestId("browser-home")).toBeInTheDocument();
  });

  it("pins, reorders and closes other tabs from the tab context menu", async () => {
    const { host } = renderWorkspace();
    await ready(host);
    fireEvent.click(screen.getByTestId("browser-new-tab"));
    await waitFor(() => expect(within(host).getAllByTestId("browser-tab")).toHaveLength(2));
    fireEvent.contextMenu(within(host).getAllByTestId("browser-tab")[0]);
    await waitFor(() => expect(screen.getByTestId("browser-tab-menu")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("browser-tab-menu-pin"));
    await waitFor(() => expect(within(host).getAllByTestId("browser-tab")[0]).toHaveAttribute("data-pinned", "true"));
    // The pinned tab moves to the front; close-others from it keeps just that tab.
    fireEvent.contextMenu(within(host).getAllByTestId("browser-tab")[0]);
    await waitFor(() => expect(screen.getByTestId("browser-tab-menu")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("browser-tab-menu-close-others"));
    await waitFor(() => expect(within(host).getAllByTestId("browser-tab")).toHaveLength(1));
    expect(within(host).getAllByTestId("browser-tab")[0]).toHaveAttribute("data-pinned", "true");
  });

  it("restores the last session only after an explicit choice, keeps deferred tabs unloaded, and offers restoration from More", async () => {
    resetBrowserStubForTests();
    resetBrowserStubTimersForTests();
    seedScenario({
      restore: [
        { url: `${ORIGIN}/a`, title: "Page A", kind: "web" },
        { url: `${ORIGIN}/b`, title: "Page B", kind: "web" },
      ],
      restoreGeneration: 4,
    });
    const { host } = renderWorkspace();
    await ready(host);
    await waitFor(() => expect(screen.getByTestId("browser-restore-card")).toBeInTheDocument());
    expect(screen.getByTestId("browser-restore-card")).toHaveTextContent("Restore the 2 tabs from last time?");
    // Nothing old is requested before the user decides.
    expect(browserQa.navigations).toHaveLength(0);

    fireEvent.click(screen.getByTestId("browser-restore-dismiss"));
    await waitFor(() => expect(screen.getByTestId("browser-restore-dismissed-note")).toBeInTheDocument());
    expect(within(host).getAllByTestId("browser-tab")).toHaveLength(1);

    fireEvent.click(screen.getByTestId("browser-more"));
    const restore = await within(await screen.findByTestId("browser-more-menu")).findByTestId("browser-restore-session");
    fireEvent.click(restore);
    await waitFor(() => expect(within(host).getAllByTestId("browser-tab")).toHaveLength(2));
    // Only the active (last) entry loads; the other stays deferred until selected.
    await waitFor(() => expect(screen.getByTestId("browser-site-page-b")).toBeInTheDocument());
    expect(browserQa.navigations).toHaveLength(1);
    const firstTab = within(host).getAllByTestId("browser-tab")[0];
    expect(firstTab).toHaveAttribute("data-phase", "deferred");
    fireEvent.click(firstTab);
    await waitFor(() => expect(screen.getByTestId("browser-site-page-a")).toBeInTheDocument());
    expect(browserQa.navigations).toHaveLength(2);
  });

  it("opens the find bar with Ctrl+F, applies find results, and closes back to the page with Escape", async () => {
    const { host } = renderWorkspace();
    await ready(host);
    await submitAddress(`${ORIGIN}/a`);
    await waitFor(() => expect(screen.getByTestId("browser-site-page-a")).toBeInTheDocument());
    fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    await waitFor(() => expect(screen.getByTestId("browser-find")).toBeInTheDocument());
    const input = screen.getByTestId("browser-find-input");
    await waitFor(() => expect(input).toHaveFocus());
    fireEvent.change(input, { target: { value: "zzzz-no-match" } });
    await waitFor(() => expect(screen.getByTestId("browser-find-count")).toHaveTextContent("No results"));
    fireEvent.change(input, { target: { value: "Page" } });
    await waitFor(() => expect(screen.getByTestId("browser-find-count").textContent).toMatch(/\d+ of \d+/));
    fireEvent.keyDown(input, { key: "Enter" });
    fireEvent.keyDown(input, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("browser-find")).toBeNull());
    // Find state is cleared on close.
    await waitFor(() => expect(useBrowserStore.getState().find).toBeNull());
  });

  it("prompts for a save location, tracks the download task, and reveals it after completion", async () => {
    dialogMock.selectSaveFilePath.mockResolvedValue("/tmp/browser-qa.bin");
    const { host } = renderWorkspace();
    await ready(host);
    await submitAddress(`${ORIGIN}/`);
    await waitFor(() => expect(screen.getByTestId("browser-site-home")).toBeInTheDocument());
    await act(async () => {
      fireEvent.click(screen.getByTestId("browser-site-link-download"));
    });
    await waitFor(() => expect(dialogMock.selectSaveFilePath).toHaveBeenCalledWith("browser-qa.bin", undefined, "Save from http://127.0.0.1:41234 · application/octet-stream"));
    fireEvent.click(screen.getByTestId("browser-downloads"));
    await waitFor(() => expect(screen.getByTestId("browser-panel-downloads")).toBeInTheDocument());
    await waitFor(() => expect(screen.getByTestId("browser-download-task")).toBeInTheDocument());
    await waitFor(() => expect(screen.getByTestId("browser-download-task")).toHaveAttribute("data-state", "completed"), { timeout: 4000 });
    expect(screen.getByTestId("browser-download-task")).toHaveTextContent("browser-qa.bin");
    expect(screen.getByTestId("browser-download-reveal")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("browser-download-reveal"));
    await waitFor(() => expect(browserQa.downloads.some((event) => event.event === "reveal")).toBe(true));
    // Closing the panel shows the page again and reports native visibility.
    fireEvent.click(screen.getByTestId("browser-panel-close"));
    await waitFor(() => expect(screen.queryByTestId("browser-panel-downloads")).toBeNull());
  });

  it("shows the trusted error view for a failed navigation, copies sanitized details and retries the failed target", async () => {
    resetBrowserStubForTests();
    resetBrowserStubTimersForTests();
    seedScenario({ closedPort: 45999 });
    const { host } = renderWorkspace();
    await ready(host);
    // Start from a successfully committed page so the failed navigation keeps a
    // previous committedUrl; retry must re-attempt the failed target, not reload
    // the old page.
    await submitAddress(`${ORIGIN}/a`);
    await waitFor(() => expect(screen.getByTestId("browser-site-page-a")).toBeInTheDocument());
    await submitAddress("http://127.0.0.1:45999/");
    await waitFor(() => expect(screen.getByTestId("browser-error")).toBeInTheDocument());
    expect(screen.getByTestId("browser-error-code")).toHaveTextContent("Browser engine unavailable");
    expect(screen.getByTestId("browser-retry")).toBeInTheDocument();
    // Native view stays hidden while the error overlay is shown.
    await waitFor(() => {
      const layouts = browserQa.layouts.filter((entry) => entry.visible === false);
      expect(layouts.length).toBeGreaterThan(0);
    });
    const detailText = screen.getByTestId("browser-error-details").textContent ?? "";
    expect(detailText).toContain("UNAVAILABLE");
    expect(detailText).not.toContain("127.0.0.1");
    expect(screen.getByTestId("browser-error-copy")).toBeInTheDocument();
    // Retry re-attempts the failed closed port (not the previously committed page).
    fireEvent.click(screen.getByTestId("browser-retry"));
    await waitFor(() => {
      const failed = browserQa.navigations.filter((entry) => entry.url.includes("45999") && (entry as { failed?: boolean }).failed);
      expect(failed.length).toBeGreaterThanOrEqual(2);
    });
    await waitFor(() => expect(useBrowserStore.getState().snapshot?.group.tabs[0].phase).toBe("failed"));
    const state = useBrowserStore.getState();
    expect(state.snapshot?.group.tabs[0].pendingUrl).toBe("http://127.0.0.1:45999/");
    // The previously committed page was not reloaded by the retry.
    expect(state.snapshot?.group.tabs[0].committedUrl).toBe(`${ORIGIN}/a`);
    expect(browserQa.navigations.filter((entry) => entry.url === `${ORIGIN}/a`)).toHaveLength(1);
  });

  it("protects a web form with platform leave confirmation before closing", async () => {
    seedScenario({ leave: [{ url: `${ORIGIN}/a`, source: "form.example" }] });
    const { host } = renderWorkspace();
    await ready(host);
    await submitAddress(`${ORIGIN}/a`);
    await waitFor(() => expect(screen.getByTestId("browser-site-page-a")).toBeInTheDocument());
    fireEvent.click(within(host).getByTestId("browser-tab-close"));
    await waitFor(() => expect(screen.getByTestId("browser-leave-dialog")).toBeInTheDocument());
    expect(screen.getByTestId("browser-leave-source")).toHaveTextContent("form.example");
    expect(screen.getByTestId("browser-leave-cancel")).toHaveFocus();
    fireEvent.click(screen.getByTestId("browser-leave-cancel"));
    await waitFor(() => expect(screen.queryByTestId("browser-leave-dialog")).toBeNull());
    expect(within(host).getAllByTestId("browser-tab")).toHaveLength(1);

    fireEvent.click(within(host).getByTestId("browser-tab-close"));
    await waitFor(() => expect(screen.getByTestId("browser-leave-dialog")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("browser-leave-confirm"));
    await waitFor(() => expect(screen.getByTestId("browser-home")).toBeInTheDocument());
    expect(within(host).getByTestId("browser-tab-title")).toHaveTextContent("New tab");
  });

  it("unmounts cleanly while the ControlBar host stays mounted and remounts into the same host", async () => {
    const host = document.createElement("div");
    host.setAttribute("data-testid", "browser-tab-strip-host");
    document.body.appendChild(host);
    const first = render(<BrowserWorkspace tabStripHost={host} />);
    await ready(host);
    expect(host.querySelectorAll('[data-testid="browser-tab-strip"]')).toHaveLength(1);
    expect(() => first.unmount()).not.toThrow();
    await waitFor(() => expect(host.querySelector('[data-testid="browser-tab-strip"]')).toBeNull());
    // The hidden host survives a mode switch; re-entering browser mode reuses it.
    const second = render(<BrowserWorkspace tabStripHost={host} />);
    await ready(host);
    expect(host.querySelectorAll('[data-testid="browser-tab-strip"]')).toHaveLength(1);
    second.unmount();
  });

  it("degrades gracefully when no tab strip host is available", async () => {
    render(<BrowserWorkspace tabStripHost={null} />);
    await waitFor(() => expect(screen.getByTestId("browser-workspace")).toBeInTheDocument());
    await waitFor(() => expect(screen.getByTestId("browser-address")).toBeInTheDocument());
    expect(screen.queryByTestId("browser-tab-strip")).toBeNull();
  });

  it("occludes the native page while a shell menu is open and restores the reported layout afterwards", async () => {
    const { host } = renderWorkspace();
    await ready(host);
    await submitAddress(`${ORIGIN}/a`);
    await waitFor(() => expect(screen.getByTestId("browser-site-page-a")).toBeInTheDocument());
    await waitFor(() => expect(browserQa.layouts.some((entry) => entry.visible)).toBe(true));
    const overlay = document.createElement("div");
    overlay.setAttribute("role", "menu");
    overlay.setAttribute("data-taomni-context-menu", "");
    document.body.appendChild(overlay);
    await waitFor(() => expect(useBrowserStore.getState().shellOcclusionCount).toBeGreaterThan(0));
    await waitFor(() => expect(browserQa.layouts.at(-1)?.visible).toBe(false));
    overlay.remove();
    await waitFor(() => expect(useBrowserStore.getState().shellOcclusionCount).toBe(0));
    await waitFor(() => expect(browserQa.layouts.at(-1)?.visible).toBe(true));
  });
});
