import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../lib/appDialogs";
import { setLocale } from "../../lib/i18n";
import { clearPendingSettingsSection, consumePendingSettingsSection } from "../../lib/settingsNavigation";
import { deferred } from "../../lib/tests/pluginFrontendHarness";
import type { LinkWrite, WebLinkPreference } from "../../lib/webLinks/client";
import { WebLinkSettings } from "./WebLinkSettings";

const ipc = vi.hoisted(() => ({ read: vi.fn(), save: vi.fn(), listen: vi.fn(), stop: vi.fn() }));
vi.mock("../../lib/webLinks/client", () => ({
  readWebLinkPreference: ipc.read, saveWebLinkPreference: ipc.save, listenWebLinkPreference: ipc.listen,
}));
const ask: WebLinkPreference = { target: "ask", revision: "legacy:app:4:ask", warning: false };
const system: WebLinkPreference = { target: "system", revision: "choice:1", warning: false };
const plugin: WebLinkPreference = { target: "plugin", revision: "document:2", warning: false };

function show() {
  return render(<AppDialogProvider><WebLinkSettings /></AppDialogProvider>);
}
const radio = (value: string) => screen.getByTestId("web-links-" + value);
const retry = () => fireEvent.click(screen.getByTestId("web-links-retry"));
function reset() {
  const trigger = screen.getByTestId("web-links-reset");
  trigger.focus();
  fireEvent.click(trigger);
}

beforeEach(() => {
  setLocale("en");
  clearPendingSettingsSection();
  vi.resetAllMocks();
  ipc.read.mockResolvedValue(ask);
  ipc.save.mockResolvedValue({ accepted: true, preference: system });
  ipc.listen.mockResolvedValue(ipc.stop);
});
afterEach(() => {
  cleanup();
  setLocale("en");
  clearPendingSettingsSection();
});

describe("General web link settings", () => {
  it("offers the browser only with an eligible native receipt and waits for the committed choice", async () => {
    ipc.read.mockResolvedValue({ ...ask, revision: "document:1", browserReady: true });
    ipc.save.mockResolvedValue({ accepted: true, preference: { ...plugin, browserReady: true } });
    show();
    const option = await screen.findByTestId("web-links-plugin");
    expect(option).toBeEnabled();
    fireEvent.click(option);
    await waitFor(() => expect(option).toBeChecked());
    expect(ipc.save).toHaveBeenCalledWith("document:1", "plugin");
    expect(screen.queryByTestId("web-links-unavailable")).toBeNull();
  });

  it("loads without initializing a browser or offering an unavailable destination", async () => {
    const first = deferred<WebLinkPreference>();
    ipc.read.mockReturnValueOnce(first.promise);
    const view = show();
    expect(screen.getByTestId("web-links-status")).toHaveTextContent("Loading");
    expect(screen.getByTestId("web-links-reset")).toBeDisabled();
    await act(async () => first.resolve(ask));
    expect(radio("ask")).toBeChecked();
    expect(radio("system")).not.toBeChecked();
    expect(screen.queryByTestId("web-links-plugin")).toBeNull();
    expect(screen.queryByTestId("web-links-modified")).toBeNull();
    expect(ipc.save).not.toHaveBeenCalled();
    view.unmount();
    expect(ipc.stop).toHaveBeenCalledTimes(1);
  });

  it("ignores retired Browser notifications and continues to follow the Core preference", async () => {
    show();
    await screen.findByTestId("web-links-target");
    await act(async () => {
      window.dispatchEvent(new Event("taomni:legacy-link-source-ready"));
      window.dispatchEvent(new Event("taomni:browser-preferences"));
    });
    expect(ipc.read).toHaveBeenCalledOnce();
    ipc.read.mockResolvedValueOnce(system);
    await act(async () => { ipc.listen.mock.calls[0][0](); });
    expect(ipc.read).toHaveBeenCalledTimes(2);
    expect(radio("system")).toBeChecked();
    expect(ipc.save).not.toHaveBeenCalled();
  });

  it("saves immediately and changes the checked radio only on a confirmed receipt", async () => {
    const result = deferred<LinkWrite>();
    ipc.save.mockReturnValueOnce(result.promise);
    show();
    await screen.findByTestId("web-links-target");
    fireEvent.click(radio("system"));
    expect(ipc.save).toHaveBeenCalledExactlyOnceWith(ask.revision, "system");
    expect(radio("ask")).toBeChecked();
    expect(radio("system")).toBeDisabled();
    expect(screen.getByTestId("web-links-status")).toHaveTextContent("Saving");
    fireEvent.click(radio("ask"));
    await act(async () => result.resolve({ accepted: true, preference: system }));
    expect(radio("system")).toBeChecked();
    expect(screen.getByTestId("web-links-status")).toHaveTextContent("saved");
    expect(screen.getByTestId("web-links-modified")).toHaveTextContent("1 changed");
    expect(ipc.save).toHaveBeenCalledTimes(1);
  });

  it("supports keyboard navigation between native radios in both languages", async () => {
    setLocale("zh-CN");
    const user = userEvent.setup();
    show();
    const group = await screen.findByRole("radiogroup", { name: "网页链接" });
    expect(group).toHaveTextContent("打开前询问");
    radio("ask").focus();
    await user.keyboard("{ArrowRight}");
    await waitFor(() => expect(radio("system")).toBeChecked());
    expect(ipc.save).toHaveBeenCalledExactlyOnceWith(ask.revision, "system");
    act(() => setLocale("en"));
    expect(screen.getByRole("radiogroup", { name: "Web links" })).toHaveTextContent("System browser");
    expect(radio("system")).toBeChecked();
    expect(ipc.read).toHaveBeenCalledTimes(1);
  });

  it("retains the confirmed selection and failed draft until a successful retry", async () => {
    ipc.save.mockRejectedValueOnce(new Error("private storage detail"));
    show();
    fireEvent.click(await screen.findByTestId("web-links-system"));
    const error = await screen.findByRole("alert");
    expect(error).toHaveTextContent("Could not save");
    expect(error).not.toHaveTextContent("private");
    expect(screen.getByTestId("web-links-draft")).toHaveTextContent("System browser");
    expect(radio("ask")).toBeChecked();
    expect(radio("system")).not.toBeChecked();
    expect(screen.queryByTestId("web-links-modified")).toBeNull();
    retry();
    await waitFor(() => expect(radio("system")).toBeChecked());
    expect(ipc.save).toHaveBeenNthCalledWith(2, ask.revision, "system");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows the newest revision on conflict and waits for an explicit retry", async () => {
    ipc.save.mockResolvedValueOnce({ accepted: false, preference: plugin });
    show();
    fireEvent.click(await screen.findByTestId("web-links-system"));
    expect(await screen.findByRole("alert")).toHaveTextContent("another window");
    expect(radio("plugin")).toBeChecked();
    expect(radio("plugin")).toBeDisabled();
    expect(screen.getByTestId("web-links-draft")).toHaveTextContent("System browser");
    expect(ipc.save).toHaveBeenCalledTimes(1);
    retry();
    await waitFor(() => expect(radio("system")).toBeChecked());
    expect(ipc.save).toHaveBeenNthCalledWith(2, plugin.revision, "system");
    expect(screen.queryByTestId("web-links-plugin")).toBeNull();
  });

  it("keeps a stored plugin choice visible and opens only the module store when requested", async () => {
    ipc.read.mockResolvedValue(plugin);
    show();
    expect(await screen.findByTestId("web-links-unavailable")).toHaveTextContent("unavailable");
    expect(radio("plugin")).toBeChecked();
    expect(radio("plugin")).toBeDisabled();
    expect(consumePendingSettingsSection()).toBeNull();
    fireEvent.click(screen.getByTestId("web-links-manage"));
    expect(consumePendingSettingsSection()?.id).toBe("module-store");
    expect(ipc.save).not.toHaveBeenCalled();
  });

  it("offers a retry on a read failure and leaves a warned legacy row untouched", async () => {
    ipc.read.mockRejectedValueOnce(new Error("private")).mockResolvedValueOnce({ ...ask, warning: true });
    show();
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not load");
    expect(screen.queryByTestId("web-links-target")).toBeNull();
    retry();
    expect(await screen.findByTestId("web-links-warning")).toHaveTextContent("unchanged");
    expect(radio("ask")).toBeChecked();
    expect(ipc.read).toHaveBeenCalledTimes(2);
    expect(ipc.save).not.toHaveBeenCalled();
  });

  it("requires explicit confirmation to reset only links, and retains state after failed reset", async () => {
    ipc.read.mockResolvedValue(system);
    ipc.save.mockRejectedValueOnce(new Error("disk full"))
      .mockResolvedValueOnce({ accepted: true, preference: { ...ask, revision: "choice:2" } });
    show();
    await screen.findByTestId("web-links-system");
    reset();
    expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("only the web link preference");
    fireEvent.keyDown(screen.getByTestId("confirm-dialog"), { key: "Escape" });
    expect(ipc.save).not.toHaveBeenCalled();
    expect(screen.getByTestId("web-links-reset")).toHaveFocus();
    reset();
    fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not save");
    expect(radio("system")).toBeChecked();
    expect(screen.getByTestId("web-links-draft")).toHaveTextContent("Ask before opening");
    retry();
    await waitFor(() => expect(radio("ask")).toBeChecked());
    expect(ipc.save.mock.calls).toEqual([[system.revision, "ask"], [system.revision, "ask"]]);
    expect(screen.queryByTestId("web-links-modified")).toBeNull();
  });

  it("invalidates a reset prompt if the owner revision changes while it is open", async () => {
    ipc.read.mockResolvedValueOnce(system).mockResolvedValueOnce(plugin);
    show();
    await screen.findByTestId("web-links-system");
    reset();
    await screen.findByTestId("confirm-dialog");
    await act(async () => ipc.listen.mock.calls[0][0]());
    fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
    await waitFor(() => expect(radio("plugin")).toBeChecked());
    expect(ipc.save).not.toHaveBeenCalled();
  });

  it("retires late reads and coalesces notifications during a save", async () => {
    const first = deferred<WebLinkPreference>();
    const result = deferred<LinkWrite>();
    ipc.read.mockReturnValueOnce(first.promise).mockResolvedValueOnce(ask).mockResolvedValueOnce(system);
    ipc.save.mockReturnValueOnce(result.promise);
    show();
    const notify = ipc.listen.mock.calls[0][0];
    await act(async () => notify());
    expect(radio("ask")).toBeChecked();
    await act(async () => first.resolve(plugin));
    expect(screen.queryByTestId("web-links-plugin")).toBeNull();
    fireEvent.click(radio("system"));
    act(() => { notify(); notify(); });
    expect(ipc.read).toHaveBeenCalledTimes(2);
    await act(async () => result.resolve({ accepted: true, preference: system }));
    expect(ipc.read).toHaveBeenCalledTimes(3);
    expect(radio("system")).toBeChecked();
    expect(screen.getByTestId("web-links-status")).toHaveTextContent("saved");
  });
});
