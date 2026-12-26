import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../lib/appDialogs";
import { setLocale } from "../../lib/i18n";
import { FILE_OPEN_PREFERENCES_KEY } from "../../lib/openFile/preferences";
import {
  defaultBrowserPreferences,
  type BrowserPreferences,
  type BrowserPreferencesWriteResult,
  type BrowserDataClearResult,
} from "../../lib/ipc/browser";
import { LOCAL_HTML_MIGRATION_EVENT, resetLegacyHtmlMigrationForTests } from "../../lib/browser/localHtmlPreferences";
import { BrowserSettingsPanel } from "./BrowserSettingsPanel";
import { BrowserLeaveConfirmDialog } from "../browser/BrowserLeaveConfirmDialog";
import { requestLeaveConfirmation, submitBrowserLeaveDecision, useBrowserLeavePromptStore } from "../../lib/browser/closePromptStore";
import wkRouteObserver from "../../../.agents/skills/qa-ui-auto/scripts/qa_ui_auto/wk_route_observe.js?raw";
import { useBrowserPreferencesStore } from "./browser/browserPreferencesStore";
import { useBrowserStore } from "../../stores/browserStore";
import type { BrowserBinding } from "../../lib/ipc/browserIdentity";

function bindOrdinary(id: string) {
  const binding: BrowserBinding = {
    mountId: "mount", leaseId: "lease-" + id, epoch: 1, windowLabel: "main",
    groupId: "group-" + id, generation: "g",
    context: { kind: "regular", contextId: "ctx-" + id, identityId: id, generation: "g" },
  };
  useBrowserStore.setState({ identityBinding: binding });
}
function held<T>() {
  let release!: (result: T) => void;
  const promise = new Promise<T>(resolve => { release = resolve; });
  return { promise, release };
}


const browserIpc = vi.hoisted(() => ({
  read: vi.fn(),
  write: vi.fn(),
  dataClear: vi.fn(),
}));
const appIpc = vi.hoisted(() => ({
  testProxyConnection: vi.fn(async () => "Connected"),
  listSessions: vi.fn(async () => []),
}));

vi.mock("../../lib/ipc/browser", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc/browser")>();
  return {
    ...actual,
    browserPreferencesRead: browserIpc.read,
    browserPreferencesWrite: browserIpc.write,
    browserDataClear: browserIpc.dataClear,
  };
});

vi.mock("../../lib/ipc", () => ({
  getAppProxyConfig: vi.fn(),
  saveAppProxyConfig: vi.fn(),
  getSession: vi.fn(),
  listSessions: appIpc.listSessions,
  saveSession: vi.fn(),
  testProxyConnection: appIpc.testProxyConnection,
  vaultStatus: vi.fn(async () => ({ state: "unlocked" })),
  vaultPut: vi.fn(async () => ({ reference: "vault:browser" })),
  VAULT_LOCKED_EVENT: "taomni:vault-locked",
}));

function preferences(overrides: Partial<BrowserPreferences> = {}, revision = 4): BrowserPreferences {
  return { ...defaultBrowserPreferences(), ...overrides, revision };
}

function accepted(prefs: BrowserPreferences, revision = prefs.revision + 1): BrowserPreferencesWriteResult {
  return { accepted: true, conflict: false, revision, preferences: { ...prefs, revision } };
}

function renderPanel() {
  return render(<AppDialogProvider><BrowserSettingsPanel /></AppDialogProvider>);
}

beforeEach(() => {
  setLocale("en");
  window.localStorage.clear();
  resetLegacyHtmlMigrationForTests();
  browserIpc.read.mockReset();
  browserIpc.write.mockReset();
  browserIpc.dataClear.mockReset();
  appIpc.testProxyConnection.mockClear();
  useBrowserPreferencesStore.setState({
    confirmed: null,
    loading: false,
    saving: false,
    error: null,
    errorKind: null,
    justSaved: false,
    lastFailed: null,
  });
  browserIpc.read.mockResolvedValue(preferences());
  browserIpc.write.mockImplementation(async (_revision: number, next: BrowserPreferences) => accepted(next));
});

afterEach(cleanup);

async function openPanel() {
  renderPanel();
  await waitFor(() => expect(screen.getByTestId("browser-link-target")).toBeInTheDocument());
}

describe("BrowserSettingsPanel", () => {
  it.each(["app", "custom", "none"] as const)("shows the requested %s connection in its original review before any confirmed write", async (mode) => {
    const old = mode === "none" ? "app" : "none";
    const base = preferences();
    base.network = { ...base.network, mode: old };
    browserIpc.read.mockResolvedValue(base);
    browserIpc.write.mockResolvedValue({
      accepted: false, conflict: false, revision: base.revision, preferences: base,
      leaveRequired: { token: "original-review", state: "unknown", platformLeaveSupported: false,
        items: [{ tabId: "owned-page", source: "example.test" }], rebuildViews: ["owned-page"] },
    });
    render(<AppDialogProvider><BrowserSettingsPanel /><BrowserLeaveConfirmDialog /></AppDialogProvider>);
    const select = await screen.findByTestId("browser-proxy-mode");
    expect(select).toHaveValue(old);
    const expectedLabel = (select.querySelector(`option[value="${mode}"]`) as HTMLOptionElement).textContent!;
    fireEvent.change(select, { target: { value: mode } });
    const review = await screen.findByTestId("browser-leave-dialog");
    try {
      const label = within(review).getByTestId("browser-leave-route-mode");
      expect(label).toBeVisible();
      expect(label).toHaveAttribute("data-mode", mode);
      expect(label).toHaveTextContent(expectedLabel);
      expect(label).toHaveTextContent(/requested/i);
      if (mode === "app") {
        // Layout is not implemented by jsdom. Only mark these actual mounted
        // original elements visible, then execute the hosted read-only oracle.
        for (const element of [review, label, within(review).getByTestId("browser-leave-source"),
          within(review).getByTestId("browser-leave-cancel"), within(review).getByTestId("browser-leave-confirm"),
          within(review).getByTestId("browser-leave-reload-count")]) {
          vi.spyOn(element, "getClientRects").mockReturnValue([{ width: 24, height: 24 }] as unknown as DOMRectList);
        }
        const read = (origin: string) => new Function(wkRouteObserver.replace("__ROUTE_MODE__", JSON.stringify(mode))
          .replace("__ROUTE_ORIGIN__", JSON.stringify(origin)).replace("__ROUTE_CLOSED_PORT__", "0"))();
        const found = read("example.test");
        expect(found).toMatchObject({ state: "shown", isolated: true, originalSource: true,
          oneView: true, visibleDestination: true, ownerMatches: true, enabled: true });
        expect(found.presentation).toMatch(/^[1-9][0-9]*$/);
        expect(JSON.stringify(found)).not.toContain("original-review");
        expect(JSON.stringify(found)).not.toContain("example.test");
        expect(read("different.test").originalSource).toBe(false);
      }
      expect(within(review).getByTestId("browser-leave-source")).toHaveTextContent("example.test");
      expect(within(review).getByTestId("browser-leave-meta")).toHaveAttribute("data-reload-count", "1");
      expect(browserIpc.write).toHaveBeenCalledTimes(1);
    } finally {
      fireEvent.click(within(review).getByTestId("browser-leave-cancel"));
      await waitFor(() => expect(screen.queryByTestId("browser-leave-dialog")).not.toBeInTheDocument());
    }
    expect(browserIpc.write).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.getByTestId("browser-proxy-mode")).toHaveValue(old));
  });

  it("never transfers a prior confirmation to a replacement review with identical impacts", async () => {
    const a = { intent: "switch", generic: true, destinationMode: "app", leave: [],
      platformLeaveSupported: false, reloadCount: 1 } as const;
    const original = { ...a, leave: [] }, replacement = { ...a, leave: [] };
    const first = requestLeaveConfirmation(original);
    const id = useBrowserLeavePromptStore.getState().presentation;
    submitBrowserLeaveDecision(false, original);
    await expect(first).resolves.toBe(false);
    const next = requestLeaveConfirmation(replacement);
    try {
      expect(useBrowserLeavePromptStore.getState().presentation).toBeGreaterThan(id);
      submitBrowserLeaveDecision(true, original);
      expect(useBrowserLeavePromptStore.getState().request).toBe(replacement);
    } finally {
      submitBrowserLeaveDecision(false, replacement);
      await expect(next).resolves.toBe(false);
    }
  });

  it("drops the previous identity's proxy setting immediately and reloads the actual new owner", async () => {
    bindOrdinary("background");
    const direct = preferences();
    const follow = { ...direct, network: { ...direct.network, mode: "app" as const } };
    const fresh = held<BrowserPreferences>();
    browserIpc.read.mockResolvedValueOnce(follow).mockReturnValueOnce(fresh.promise);
    await openPanel();
    expect(screen.getByTestId("browser-proxy-mode")).toHaveValue("app");
    act(() => bindOrdinary("foreground"));
    expect(screen.queryByTestId("browser-proxy-mode")).not.toBeInTheDocument();
    await act(async () => fresh.release(direct));
    expect(await screen.findByTestId("browser-proxy-mode")).toHaveValue("none");
    expect(browserIpc.write).not.toHaveBeenCalled();
  });

  it("does not publish a delayed read from a displaced ordinary binding", async () => {
    bindOrdinary("a");
    const old = held<BrowserPreferences>(), fresh = preferences();
    browserIpc.read.mockReturnValueOnce(old.promise).mockResolvedValueOnce(fresh);
    const previousLoad = useBrowserPreferencesStore.getState().load();
    bindOrdinary("b");
    await useBrowserPreferencesStore.getState().load();
    old.release({ ...fresh, network: { ...fresh.network, mode: "app" } });
    await previousLoad;
    expect(useBrowserPreferencesStore.getState().confirmed).toEqual(fresh);
    expect(browserIpc.read).toHaveBeenCalledTimes(2);
  });

  it("does not retry or publish an outgoing identity's late conflict on a fresh binding", async () => {
    bindOrdinary("a");
    const reply = held<BrowserPreferencesWriteResult>(), initial = preferences();
    browserIpc.read.mockResolvedValue(initial);
    await useBrowserPreferencesStore.getState().load();
    browserIpc.write.mockReturnValueOnce(reply.promise);
    const saving = useBrowserPreferencesStore.getState().save(p => ({ ...p, network: { ...p.network, mode: "app" } }));
    await waitFor(() => expect(browserIpc.write).toHaveBeenCalledTimes(1));
    bindOrdinary("b");
    await useBrowserPreferencesStore.getState().load();
    reply.release({ accepted: false, conflict: true, revision: initial.revision + 1, preferences: initial });
    expect(await saving).toBe(false);
    expect(browserIpc.write).toHaveBeenCalledTimes(1);
    expect(browserIpc.read).toHaveBeenCalledTimes(2);
    expect(useBrowserPreferencesStore.getState().confirmed).toEqual(initial);
    expect(useBrowserPreferencesStore.getState().lastFailed).toBeNull();
  });

  it.each(["en", "zh-CN"] as const)("renders translated browser settings in %s", async (locale) => {
    setLocale(locale);
    await openPanel();
    expect(document.body.textContent).not.toContain("browserSettings.");
    expect(screen.getByTestId("browser-proxy-mode")).toHaveAccessibleName(
      locale === "en" ? "Connection mode" : "连接方式",
    );
  });

  it("defaults web traffic to direct and preserves both independent proxy configurations", async () => {
    await openPanel();
    const mode = screen.getByTestId("browser-proxy-mode");
    expect(mode).toHaveValue("none");
    expect(within(mode).getAllByRole("option").map((option) => option.getAttribute("value")))
      .toEqual(["none", "app", "custom"]);
    expect(screen.getByTestId("browser-local-html-proxy-mode")).toHaveValue("app");
    fireEvent.change(mode, { target: { value: "app" } });
    await screen.findByTestId("browser-proxy-app-hint");
    expect(browserIpc.write).toHaveBeenCalledWith(4, expect.objectContaining({
      network: expect.objectContaining({ mode: "app" }),
      localHtml: defaultBrowserPreferences().localHtml,
    }));
  });

  it("shows loading and load failure with an explicit retry", async () => {
    browserIpc.read.mockRejectedValueOnce(new Error("preferences unavailable"));
    renderPanel();
    await waitFor(() => expect(screen.getByTestId("browser-settings-error")).toHaveTextContent("Could not load browser settings."));
    expect(screen.getByTestId("browser-settings-error")).toHaveTextContent("preferences unavailable");
    browserIpc.read.mockResolvedValueOnce(preferences());
    fireEvent.click(screen.getByTestId("browser-settings-retry"));
    await waitFor(() => expect(screen.getByTestId("browser-link-target")).toBeInTheDocument());
  });

  it("saves the link target immediately and marks the changed section", async () => {
    await openPanel();
    expect(screen.getByTestId("browser-link-default-internal")).toHaveAttribute("aria-checked", "true");
    fireEvent.click(screen.getByTestId("browser-link-default-system"));
    await waitFor(() => expect(browserIpc.write).toHaveBeenCalledTimes(1));
    expect(browserIpc.write).toHaveBeenCalledWith(4, expect.objectContaining({ linkTarget: "system", revision: 4 }));
    await waitFor(() => expect(screen.getByTestId("browser-link-default-system")).toHaveAttribute("aria-checked", "true"));
    expect(screen.getByTestId("browser-settings-changed")).toHaveTextContent("1 changed");
    expect(screen.getByTestId("browser-settings-modified-links")).toBeInTheDocument();
    expect(screen.getByTestId("browser-settings-status")).toHaveTextContent("Saved");
  });

  it("keeps the confirmed value on write failure, shows an error and retries the same edit", async () => {
    await openPanel();
    browserIpc.write.mockRejectedValueOnce(new Error("storage denied"));
    fireEvent.click(screen.getByTestId("browser-link-default-system"));
    await waitFor(() => expect(screen.getByTestId("browser-settings-error")).toBeInTheDocument());
    expect(screen.getByTestId("browser-settings-error")).toHaveTextContent("Could not save the link opening preference");
    expect(screen.getByTestId("browser-settings-error")).toHaveTextContent("storage denied");
    // The UI never pretends the write succeeded.
    expect(screen.getByTestId("browser-link-default-internal")).toHaveAttribute("aria-checked", "true");
    expect(screen.getByTestId("browser-link-default-system")).toHaveAttribute("aria-checked", "false");
    expect(screen.queryByTestId("browser-settings-changed")).toBeNull();

    fireEvent.click(screen.getByTestId("browser-settings-retry"));
    await waitFor(() => expect(browserIpc.write).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getByTestId("browser-link-default-system")).toHaveAttribute("aria-checked", "true"));
    expect(screen.queryByTestId("browser-settings-error")).toBeNull();
  });

  it("re-reads on a revision conflict and re-applies the edit once", async () => {
    await openPanel();
    const fresh = preferences({ linkTarget: "internal" }, 7);
    browserIpc.write
      .mockResolvedValueOnce({ accepted: false, conflict: true, revision: 7 })
      .mockImplementationOnce(async (_revision, next) => accepted(next, 8));
    browserIpc.read.mockResolvedValueOnce(fresh);
    fireEvent.click(screen.getByTestId("browser-link-default-system"));
    await waitFor(() => expect(screen.getByTestId("browser-link-default-system")).toHaveAttribute("aria-checked", "true"));
    expect(browserIpc.read).toHaveBeenCalledTimes(2);
    expect(browserIpc.write).toHaveBeenNthCalledWith(2, 7, expect.objectContaining({ linkTarget: "system" }));
  });

  it("validates a custom search template in its own modal and keeps unsaved edits protected", async () => {
    await openPanel();
    fireEvent.click(screen.getByTestId("browser-search-template-edit"));
    const input = await screen.findByTestId("browser-search-template");
    expect(input).toHaveFocus();
    fireEvent.change(input, { target: { value: "http://insecure.example/?q={query}" } });
    fireEvent.click(screen.getByTestId("browser-search-template-save"));
    expect(await screen.findByTestId("browser-search-template-error")).toBeVisible();
    expect(browserIpc.write).not.toHaveBeenCalled();

    fireEvent.change(input, { target: { value: "https://search.example/?q={query}" } });
    fireEvent.click(screen.getByTestId("browser-search-template-save"));
    await waitFor(() => expect(browserIpc.write).toHaveBeenCalledWith(4, expect.objectContaining({
      searchTemplate: "https://search.example/?q={query}",
    })));
    await waitFor(() => expect(screen.queryByTestId("browser-search-template-modal")).toBeNull());
    expect(screen.getByTestId("browser-search-template-current")).toHaveTextContent("https://search.example/?q={query}");
    expect(screen.getByTestId("browser-search-engine")).toHaveValue("custom");

    // Unsaved edits: Cancel asks first, "Keep editing" retains the draft.
    fireEvent.click(screen.getByTestId("browser-search-template-edit"));
    const reopened = await screen.findByTestId("browser-search-template");
    fireEvent.change(reopened, { target: { value: "https://draft.example/?q={query}" } });
    fireEvent.click(screen.getByTestId("browser-search-template-cancel"));
    const dialog = await screen.findByTestId("confirm-dialog");
    fireEvent.click(within(dialog).getByTestId("confirm-dialog-cancel"));
    expect(screen.getByTestId("browser-search-template-modal")).toBeInTheDocument();
    expect(screen.getByTestId("browser-search-template")).toHaveValue("https://draft.example/?q={query}");

    // Confirming the discard closes without writing.
    fireEvent.click(screen.getByTestId("browser-search-template-cancel"));
    const discard = await screen.findByTestId("confirm-dialog");
    fireEvent.click(within(discard).getByTestId("confirm-dialog-confirm"));
    await waitFor(() => expect(screen.queryByTestId("browser-search-template-modal")).toBeNull());
    expect(browserIpc.write).toHaveBeenCalledTimes(1);
  });

  it("keeps the custom template draft and modal open when saving fails", async () => {
    await openPanel();
    fireEvent.click(screen.getByTestId("browser-search-template-edit"));
    const input = await screen.findByTestId("browser-search-template");
    fireEvent.change(input, { target: { value: "https://search.example/?q={query}" } });
    browserIpc.write.mockRejectedValueOnce(new Error("write failed"));
    fireEvent.click(screen.getByTestId("browser-search-template-save"));
    expect(await screen.findByTestId("browser-search-template-save-error")).toHaveTextContent("write failed");
    expect(screen.getByTestId("browser-search-template-modal")).toBeInTheDocument();
    expect(screen.getByTestId("browser-search-template")).toHaveValue("https://search.example/?q={query}");
    fireEvent.click(screen.getByTestId("browser-search-template-save"));
    await waitFor(() => expect(screen.queryByTestId("browser-search-template-modal")).toBeNull());
    expect(screen.getByTestId("browser-search-template-current")).toHaveTextContent("https://search.example/?q={query}");
  });

  it("never submits or silently dismisses a manually entered but unstored proxy password", async () => {
    await openPanel();
    fireEvent.change(screen.getByTestId("browser-proxy-mode"), { target: { value: "custom" } });
    fireEvent.click(await screen.findByTestId("browser-proxy-custom"));
    fireEvent.click(await screen.findByTestId("browser-proxy-mode-manual"));
    const password = await screen.findByTestId("browser-proxy-password");
    const save = screen.getByTestId("browser-proxy-save");
    fireEvent.change(password, { target: { value: "unit-fixture-only" } });
    expect(save).toBeDisabled();
    expect(screen.getByTestId("browser-proxy-password-pending")).toHaveTextContent(/store or clear/i);
    fireEvent.click(save);
    expect(screen.getByTestId("browser-proxy-modal")).toBeVisible();
    expect(browserIpc.write).toHaveBeenCalledTimes(1); // only the mode change
    fireEvent.click(screen.getByTestId("browser-proxy-cancel"));
    fireEvent.click(within(await screen.findByTestId("confirm-dialog")).getByTestId("confirm-dialog-cancel"));
    expect(password).toHaveValue("unit-fixture-only");
    fireEvent.click(screen.getByTestId("browser-proxy-password-store"));
    await waitFor(() => expect(password).toHaveValue(""));
    expect(save).toBeEnabled();
    fireEvent.click(save);
    await waitFor(() => expect(screen.queryByTestId("browser-proxy-modal")).toBeNull());
    const persisted = browserIpc.write.mock.calls.at(-1)?.[1];
    expect(persisted.network.custom.password_ref).toBe("vault:browser");
    expect(JSON.stringify(persisted)).not.toContain("unit-fixture-only");
  });

  it("reads the identity's stored route again when Settings is reopened, never showing old credentials while it reads", async () => {
    const view = renderPanel();
    await waitFor(() => expect(screen.getByTestId("browser-proxy-mode")).toHaveValue("none"));
    view.unmount();
    const fresh = held<BrowserPreferences>();
    browserIpc.read.mockReturnValueOnce(fresh.promise);
    renderPanel();
    expect(screen.queryByTestId("browser-proxy-mode")).toBeNull();
    expect(screen.getByTestId("browser-settings-loading")).toBeVisible();
    const returned = preferences({}, 5);
    returned.network.mode = "custom";
    await act(async () => fresh.release(returned));
    expect(await screen.findByTestId("browser-proxy-mode")).toHaveValue("custom");
  });

  it("does not replace an accepted custom route with a stale same-owner direct read", async () => {
    await openPanel();
    const old = held<BrowserPreferences>();
    browserIpc.read.mockReturnValueOnce(old.promise);
    let refresh!: Promise<void>;
    act(() => { refresh = useBrowserPreferencesStore.getState().refresh(); });
    fireEvent.change(screen.getByTestId("browser-proxy-mode"), { target: { value: "custom" } });
    await waitFor(() => expect(screen.getByTestId("browser-proxy-mode")).toHaveValue("custom"));
    await act(async () => { old.release(preferences()); await refresh; });
    expect(screen.getByTestId("browser-proxy-mode")).toHaveValue("custom");
    expect(useBrowserPreferencesStore.getState().confirmed?.revision).toBe(5);
  });

  it("edits a custom browser proxy in a separate layer and tests the proxy connection", async () => {
    await openPanel();
    fireEvent.change(screen.getByTestId("browser-proxy-mode"), { target: { value: "custom" } });
    await waitFor(() => expect(browserIpc.write).toHaveBeenCalledWith(4, expect.objectContaining({
      network: expect.objectContaining({ mode: "custom" }),
    })));
    fireEvent.click(await screen.findByTestId("browser-proxy-custom"));
    const modal = await screen.findByTestId("browser-proxy-modal");
    expect(within(modal).getByTestId("browser-proxy-mode-session")).toHaveFocus();
    expect(within(modal).getByTestId("browser-proxy-status")).toHaveTextContent("Not tested yet.");
    // AppProxyPanel's connection test runs against the proxy form's own host.
    fireEvent.change(within(modal).getByPlaceholderText("Proxy host"), { target: { value: "proxy.example" } });
    fireEvent.click(within(modal).getByTestId("browser-proxy-test"));
    await waitFor(() => expect(within(modal).getByTestId("browser-proxy-status")).toHaveTextContent("Connected"));
    expect(appIpc.testProxyConnection).toHaveBeenCalledWith(
      "http", "proxy.example", 3128, "", "", "www.bing.com", 443,
    );
    fireEvent.click(within(modal).getByTestId("browser-proxy-save"));
    await waitFor(() => expect(browserIpc.write).toHaveBeenLastCalledWith(5, expect.objectContaining({
      network: expect.objectContaining({
        mode: "custom",
        custom: expect.objectContaining({ host: "proxy.example" }),
      }),
    })));
    await waitFor(() => expect(screen.queryByTestId("browser-proxy-modal")).toBeNull());
    expect(screen.getByTestId("browser-proxy-custom-summary")).toHaveTextContent("Custom proxy configured");
    const mode = screen.getByTestId("browser-proxy-mode");
    fireEvent.change(mode, { target: { value: "app" } });
    await screen.findByTestId("browser-proxy-app-hint");
    fireEvent.change(mode, { target: { value: "custom" } });
    expect(await screen.findByTestId("browser-proxy-custom-summary")).toHaveTextContent("Custom proxy configured");
    expect(useBrowserPreferencesStore.getState().confirmed?.network.custom.host).toBe("proxy.example");
  });

  it("protects unsaved proxy edits when closing the modal", async () => {
    await openPanel();
    fireEvent.change(screen.getByTestId("browser-proxy-mode"), { target: { value: "custom" } });
    await waitFor(() => expect(browserIpc.write).toHaveBeenCalledTimes(1));
    fireEvent.click(await screen.findByTestId("browser-proxy-custom"));
    const modal = await screen.findByTestId("browser-proxy-modal");
    fireEvent.change(within(modal).getByPlaceholderText("Proxy host"), { target: { value: "draft.example" } });
    fireEvent.click(within(modal).getByTestId("browser-proxy-cancel"));
    const dialog = await screen.findByTestId("confirm-dialog");
    expect(dialog).toHaveTextContent("Discard proxy changes?");
    fireEvent.click(within(dialog).getByTestId("confirm-dialog-confirm"));
    await waitFor(() => expect(screen.queryByTestId("browser-proxy-modal")).toBeNull());
    expect(browserIpc.write).toHaveBeenCalledTimes(1);
  });

  it("confirms browsing-data cleanup with cancel focused, partial retry and standalone site-data confirmation", async () => {
    await openPanel();
    fireEvent.click(screen.getByTestId("browser-data-clear"));
    const dialog = await screen.findByTestId("browser-data-clear-dialog");
    expect(within(dialog).getByTestId("browser-data-clear-cancel")).toHaveFocus();
    fireEvent.click(within(dialog).getByTestId("browser-site-data-clear-option"));
    expect(within(dialog).getByTestId("browser-clear-site-data-warning")).toBeVisible();

    const partial: BrowserDataClearResult = {
      cleared: ["history"],
      failed: [{ scope: "siteData", error: { code: "STORAGE_FAILED", retryable: true, message: "busy" } }],
    };
    browserIpc.dataClear.mockResolvedValueOnce(partial);
    fireEvent.click(within(dialog).getByTestId("browser-data-clear-confirm"));
    await waitFor(() => expect(browserIpc.dataClear).toHaveBeenCalledWith({
      clearHistory: true,
      clearRestore: false,
      clearSiteData: true,
      clearDownloadRecords: false,
    }));
    expect(await screen.findByTestId("browser-data-result")).toHaveTextContent("Clear website data");
    expect(screen.getByTestId("browser-data-result")).toHaveTextContent("busy");
    browserIpc.dataClear.mockResolvedValueOnce({ cleared: ["siteData"], failed: [] });
    fireEvent.click(screen.getByTestId("browser-data-retry"));
    await waitFor(() => expect(browserIpc.dataClear).toHaveBeenLastCalledWith({ clearSiteData: true }));
    expect(await screen.findByText("Browsing data cleared.")).toBeInTheDocument();

    // Standalone destructive action: default focus is Cancel.
    browserIpc.dataClear.mockResolvedValueOnce({ cleared: ["siteData"], failed: [] });
    fireEvent.click(screen.getByTestId("browser-site-data-clear"));
    const confirm = await screen.findByTestId("confirm-dialog");
    expect(within(confirm).getByTestId("confirm-dialog-cancel")).toHaveFocus();
    expect(confirm).toHaveTextContent("Clear website data?");
    fireEvent.click(within(confirm).getByTestId("confirm-dialog-confirm"));
    await waitFor(() => expect(browserIpc.dataClear).toHaveBeenLastCalledWith({ clearSiteData: true }));
  });

  it("restores defaults after confirmation and keeps values when the reset write fails", async () => {
    browserIpc.read.mockResolvedValue(preferences({ linkTarget: "system", searchTemplate: "https://custom.example/?q={query}" }, 5));
    await openPanel();
    expect(screen.getByTestId("browser-settings-changed")).toHaveTextContent("2 changed");
    browserIpc.write.mockRejectedValueOnce(new Error("disk full"));
    fireEvent.click(screen.getByTestId("browser-settings-reset"));
    const failedDialog = await screen.findByTestId("confirm-dialog");
    fireEvent.click(within(failedDialog).getByTestId("confirm-dialog-confirm"));
    await waitFor(() => expect(screen.getByTestId("browser-settings-error")).toHaveTextContent("Could not reset browser settings"));
    expect(screen.getByTestId("browser-link-default-system")).toHaveAttribute("aria-checked", "true");

    fireEvent.click(screen.getByTestId("browser-settings-reset"));
    const retryDialog = await screen.findByTestId("confirm-dialog");
    fireEvent.click(within(retryDialog).getByTestId("confirm-dialog-confirm"));
    await waitFor(() => expect(screen.getByTestId("browser-link-default-internal")).toHaveAttribute("aria-checked", "true"));
    expect(browserIpc.write).toHaveBeenLastCalledWith(5, expect.objectContaining({
      linkTarget: "internal",
      searchTemplate: "https://www.bing.com/search?q={query}",
    }));
    expect(screen.queryByTestId("browser-settings-changed")).toBeNull();
  });

  it("saves local HTML scripts, network policy and its dedicated proxy", async () => {
    await openPanel();
    fireEvent.click(screen.getByTestId("browser-local-html-scripts"));
    await waitFor(() => expect(browserIpc.write).toHaveBeenCalledWith(4, expect.objectContaining({
      localHtml: expect.objectContaining({ scripts: false }),
    })));
    await waitFor(() => expect(screen.getByTestId("browser-local-html-scripts")).toHaveAttribute("aria-checked", "false"));

    fireEvent.change(screen.getByTestId("browser-local-html-network"), { target: { value: "ask" } });
    await waitFor(() => expect(browserIpc.write).toHaveBeenLastCalledWith(5, expect.objectContaining({
      localHtml: expect.objectContaining({ networkPolicy: "ask" }),
    })));

    fireEvent.change(screen.getByTestId("browser-local-html-proxy-mode"), { target: { value: "custom" } });
    await waitFor(() => expect(browserIpc.write).toHaveBeenLastCalledWith(6, expect.objectContaining({
      localHtml: expect.objectContaining({ network: expect.objectContaining({ mode: "custom" }) }),
    })));
    fireEvent.click(await screen.findByTestId("browser-local-html-custom"));
    const modal = await screen.findByTestId("browser-local-proxy-modal");
    expect(within(modal).getByTestId("browser-local-proxy-mode-session")).toHaveFocus();
    fireEvent.change(within(modal).getByPlaceholderText("Proxy host"), { target: { value: "local.proxy" } });
    fireEvent.click(within(modal).getByTestId("browser-local-proxy-save"));
    await waitFor(() => expect(browserIpc.write).toHaveBeenLastCalledWith(7, expect.objectContaining({
      localHtml: expect.objectContaining({
        network: expect.objectContaining({
          mode: "custom",
          custom: expect.objectContaining({ host: "local.proxy" }),
        }),
      }),
    })));
    expect(screen.getByTestId("browser-settings-modified-local-html")).toBeInTheDocument();
  });

  it("does not show migration complete while the current switch is rendered from an older owner revision", async () => {
    const initial = preferences({ regularOwner: "ordinary-a" });
    const fresh = held<BrowserPreferences>();
    browserIpc.read.mockResolvedValueOnce(initial).mockReturnValueOnce(fresh.promise);
    await openPanel();
    const next = { ...initial, revision: 5, localHtml: { ...initial.localHtml, scripts: false } };
    const committed = { status: "migrated", reasons: [], owner: "ordinary-a", revision: 5 };
    act(() => window.dispatchEvent(new CustomEvent(LOCAL_HTML_MIGRATION_EVENT, { detail: committed })));
    expect(screen.queryByTestId("browser-local-html-migration-done")).not.toBeInTheDocument();
    expect(screen.getByTestId("browser-local-html-migration")).toHaveAttribute("data-readback", "pending");
    expect(screen.getByTestId("browser-local-html-scripts")).toHaveAttribute("aria-checked", "true");
    act(() => window.dispatchEvent(new CustomEvent(LOCAL_HTML_MIGRATION_EVENT, { detail: { ...committed } })));
    expect(browserIpc.read).toHaveBeenCalledTimes(2);
    await act(async () => fresh.release(next));
    expect(await screen.findByTestId("browser-local-html-migration-done")).toBeVisible();
    expect(screen.getByTestId("browser-local-html-migration")).toHaveAttribute("data-readback", "current");
    expect(screen.getByTestId("browser-local-html-scripts")).toHaveAttribute("aria-checked", "false");
    expect(browserIpc.write).not.toHaveBeenCalled();
  });

  it("keeps an old profile's migration historical on another profile even with a larger revision", async () => {
    window.localStorage.setItem("taomni.browser.localHtmlMigrated.v1", JSON.stringify({
      version: 1, status: "migrated", reasons: [], revision: 5, owner: "ordinary-a",
    }));
    browserIpc.read.mockResolvedValue(preferences({ regularOwner: "ordinary-b" }, 50));
    await openPanel();
    expect(screen.getByTestId("browser-local-html-migration")).toHaveAttribute("data-readback", "historical");
    expect(screen.queryByTestId("browser-local-html-migration-done")).not.toBeInTheDocument();
    expect(browserIpc.write).not.toHaveBeenCalled();
    expect(browserIpc.read).toHaveBeenCalledTimes(1);  // foreign receipt cannot start retries
  });

  it("offers a read-only retry after a transient readback failure and never re-runs migration", async () => {
    const initial = preferences({ regularOwner: "ordinary-a" });
    const next = { ...initial, revision: 6, localHtml: { ...initial.localHtml, scripts: false } };
    window.localStorage.setItem("taomni.browser.localHtmlMigrated.v1", JSON.stringify({
      version: 1, status: "migrated", reasons: [], revision: 5, owner: "ordinary-a",
    }));
    browserIpc.read.mockResolvedValueOnce(initial).mockRejectedValueOnce(new Error("read unavailable")).mockResolvedValueOnce(next);
    await openPanel();
    expect(screen.queryByTestId("browser-local-html-migration-done")).not.toBeInTheDocument();
    fireEvent.click(await screen.findByRole("button", { name: "Read the latest settings" }));
    expect(await screen.findByTestId("browser-local-html-migration-done")).toBeVisible();
    expect(screen.getByTestId("browser-local-html-scripts")).toHaveAttribute("aria-checked", "false");
    expect(browserIpc.read).toHaveBeenCalledTimes(3);
    expect(browserIpc.write).not.toHaveBeenCalled();
  });

  it("does not reapply a conflicted preference edit to a replacement Core owner without a mounted browser", async () => {
    const a = preferences({ regularOwner: "a" }), b = preferences({ regularOwner: "b" }, 7);
    browserIpc.read.mockResolvedValueOnce(a).mockResolvedValueOnce(b);
    browserIpc.write.mockResolvedValueOnce({ accepted: false, conflict: true, revision: 7 });
    const store = useBrowserPreferencesStore.getState;
    await store().load();
    expect(await store().save(p => ({...p, linkTarget: "system"}))).toBe(false);
    expect(browserIpc.write).toHaveBeenCalledTimes(1);
    expect(store().confirmed).toEqual(a);
  });

  it("keeps the observed regular owner on a reset that builds a completely new set of defaults", async () => {
    const initial = preferences({ regularOwner: "original", linkTarget: "system" });
    browserIpc.read.mockResolvedValueOnce(initial);
    const store = useBrowserPreferencesStore.getState;
    await store().load();
    expect(await store().resetDefaults()).toBe(true);
    expect(browserIpc.write).toHaveBeenCalledWith(initial.revision, expect.objectContaining({
      regularOwner: "original", linkTarget: "internal",
    }));
  });

  it("coalesces change notifications received during the initial settings read and never refreshes a replacement owner", async () => {
    bindOrdinary("initial");
    const initial = held<BrowserPreferences>(), latest = preferences({}, 9);
    browserIpc.read.mockReturnValueOnce(initial.promise).mockResolvedValueOnce(latest);
    const store = useBrowserPreferencesStore.getState;
    const first = store().load(), a = store().refresh(), b = store().refresh();
    expect(browserIpc.read).toHaveBeenCalledTimes(1);
    initial.release(preferences({}, 2));
    await Promise.all([first, a, b]);
    expect(browserIpc.read).toHaveBeenCalledTimes(2);
    expect(store().confirmed).toEqual(latest);
    const old = held<BrowserPreferences>();
    browserIpc.read.mockReturnValueOnce(old.promise);
    const reopening = store().load(true), stale = store().refresh();
    bindOrdinary("replacement");
    old.release(preferences({}, 100));
    await Promise.all([reopening, stale]);
    expect(browserIpc.read).toHaveBeenCalledTimes(3);
    expect(store().confirmed).toBeNull();
  });

  it("shows legacy local HTML migration notices and retries a failed migration", async () => {
    window.localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, JSON.stringify({ htmlScripts: false, htmlNetwork: "ask", htmlProxyMode: "custom" }));
    browserIpc.write.mockImplementation(async (_revision: number, next: BrowserPreferences) => accepted(next));
    await openPanel();
    await waitFor(() => expect(browserIpc.write).toHaveBeenCalled());
    // A partial event with an incomplete proxy is surfaced with its reason.
    act(() => {
      window.dispatchEvent(new CustomEvent(LOCAL_HTML_MIGRATION_EVENT, {
        detail: { status: "partial", reasons: ["proxy-incomplete"], networkBlocked: true },
      }));
    });
    const notice = await screen.findByTestId("browser-local-html-migration");
    expect(within(notice).getByTestId("browser-local-html-migration-corrupt")).toBeVisible();
    expect(within(notice).getByTestId("browser-local-html-migration-proxy-missing")).toBeVisible();
    expect(within(notice).getByTestId("browser-local-html-migration-reason")).toHaveTextContent("proxy-incomplete");

    act(() => {
      window.dispatchEvent(new CustomEvent(LOCAL_HTML_MIGRATION_EVENT, {
        detail: { status: "failed", reasons: ["write-failed"], detail: "disk full" },
      }));
    });
    expect(await screen.findByTestId("browser-local-html-migration-failed")).toBeVisible();
    expect(screen.getByTestId("browser-local-html-migration-retry")).toBeVisible();
  });

  it("matches the UI contract focus cycle for the four settings modals", async () => {
    const pressTab = (shift = false) => {
      fireEvent.keyDown(document.activeElement ?? document.body, { key: "Tab", shiftKey: shift });
    };
    await openPanel();

    // Real mouse/keyboard activation focuses the opener before React mounts the
    // modal; jsdom's fireEvent.click does not, so focus it explicitly.
    const focusAndClick = (element: HTMLElement) => {
      element.focus();
      fireEvent.click(element);
    };

    // Custom search template: input is first and initial; Tab wraps at both ends.
    focusAndClick(screen.getByTestId("browser-search-template-edit"));
    const input = await screen.findByTestId("browser-search-template");
    expect(input).toHaveFocus();
    pressTab(true);
    expect(screen.getByTestId("browser-search-template-save")).toHaveFocus();
    pressTab();
    expect(input).toHaveFocus();
    fireEvent.keyDown(input, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("browser-search-template-modal")).toBeNull());
    await waitFor(() => expect(screen.getByTestId("browser-search-template-edit")).toHaveFocus());

    // Browsing-data dialog: Cancel owns initial focus; the first/last focus
    // cycle is restore-list option ↔ confirm (history-only box is disabled).
    focusAndClick(screen.getByTestId("browser-data-clear"));
    const cancel = await screen.findByTestId("browser-data-clear-cancel");
    expect(cancel).toHaveFocus();
    const restore = screen.getByTestId("browser-restore-list-clear-option");
    const confirm = screen.getByTestId("browser-data-clear-confirm");
    restore.focus();
    pressTab(true);
    expect(confirm).toHaveFocus();
    pressTab();
    expect(restore).toHaveFocus();
    cancel.focus();
    fireEvent.keyDown(cancel, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("browser-data-clear-dialog")).toBeNull());
    await waitFor(() => expect(screen.getByTestId("browser-data-clear")).toHaveFocus());

    // Browser proxy: first field (mode radio) is initial; Save is last.
    fireEvent.change(screen.getByTestId("browser-proxy-mode"), { target: { value: "custom" } });
    focusAndClick(await screen.findByTestId("browser-proxy-custom"));
    const proxyFirst = await screen.findByTestId("browser-proxy-mode-session");
    expect(proxyFirst).toHaveFocus();
    pressTab(true);
    expect(screen.getByTestId("browser-proxy-save")).toHaveFocus();
    pressTab();
    expect(proxyFirst).toHaveFocus();
    fireEvent.keyDown(proxyFirst, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("browser-proxy-modal")).toBeNull());
    await waitFor(() => expect(screen.getByTestId("browser-proxy-custom")).toHaveFocus());

    // Local HTML proxy: same cycle with its own prefix.
    fireEvent.change(screen.getByTestId("browser-local-html-proxy-mode"), { target: { value: "custom" } });
    focusAndClick(await screen.findByTestId("browser-local-html-custom"));
    const localFirst = await screen.findByTestId("browser-local-proxy-mode-session");
    expect(localFirst).toHaveFocus();
    pressTab(true);
    expect(screen.getByTestId("browser-local-proxy-save")).toHaveFocus();
    pressTab();
    expect(localFirst).toHaveFocus();
    fireEvent.keyDown(localFirst, { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("browser-local-proxy-modal")).toBeNull());
    await waitFor(() => expect(screen.getByTestId("browser-local-html-custom")).toHaveFocus());
  });
});
