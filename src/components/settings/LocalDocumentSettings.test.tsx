import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../lib/appDialogs";
import { setLocale } from "../../lib/i18n";
import type { DocumentPreference } from "../../lib/openFile/documentPolicy";
import { deferred } from "../../lib/tests/pluginFrontendHarness";
import { useVaultStore } from "../../stores/vaultStore";
import { LocalDocumentSettings } from "./LocalDocumentSettings";

// Live runtime access has its own independent profile store and tests.
vi.mock("./LocalDocumentAccess", () => ({ LocalDocumentAccess: () => null }));
const ipc = vi.hoisted(() => ({ read: vi.fn(), listen: vi.fn(), save: vi.fn(), stop: vi.fn() }));
vi.mock("../../lib/openFile/documentPolicy", async original => ({
  ...await original<typeof import("../../lib/openFile/documentPolicy")>(),
  prepareDocumentPreference: ipc.read, listenDocumentPreference: ipc.listen, saveDocumentPreference: ipc.save,
}));
const prior = useVaultStore.getState();
const empty: DocumentPreference = {
  revision: "window-token:profile-token:epoch:pending:0", scripts: false, stored: false,
  migration: "pending", authorScriptsAllowed: false,
};
const chosen = { ...empty, revision: "pending:1", scripts: true, stored: true };
const off = { ...chosen, revision: "pending:2", scripts: false };
const notified = () => act(async () => { ipc.listen.mock.calls.at(-1)![0](); });
const control = () => screen.getByTestId("local-document-scripts");
const notice = () => screen.getByTestId("local-document-migration");
const reset = () => screen.getByTestId("local-document-reset");
const confirm = () => screen.getByTestId("confirm-dialog-confirm");
const cancel = () => screen.getByTestId("confirm-dialog-cancel");
function show() {
  return render(<AppDialogProvider><LocalDocumentSettings /></AppDialogProvider>);
}
async function start(trigger = control()) {
  trigger.focus();
  fireEvent.click(trigger);
  return await screen.findByTestId("confirm-dialog");
}
async function accept(trigger = control()) {
  await start(trigger);
  fireEvent.click(confirm());
}

beforeEach(() => {
  vi.resetAllMocks();
  localStorage.clear();
  setLocale("en");
  useVaultStore.setState({ state: "unlocked", securityEpoch: 1, requiresUnlock: false, transitionPending: false });
  ipc.read.mockResolvedValue(empty);
  ipc.listen.mockResolvedValue(ipc.stop);
  ipc.save.mockResolvedValue({ accepted: true, preference: chosen });
});
afterEach(() => {
  cleanup();
  localStorage.clear();
  useVaultStore.setState(prior, true);
  setLocale("en");
});

describe("General offline document settings", () => {
  it("keeps scripts blocked and the preview offline while loading and after a pending read", async () => {
    const initial = deferred<DocumentPreference>();
    ipc.read.mockReturnValueOnce(initial.promise);
    const view = show();
    expect(screen.getByTestId("local-document-status")).toHaveTextContent("Loading");
    expect(screen.getByTestId("local-document-offline")).toHaveTextContent("network connections are blocked");
    expect(reset()).toBeDisabled();
    expect(screen.queryByRole("switch")).toBeNull();
    await act(async () => initial.resolve(empty));
    expect(control()).toHaveAccessibleName("Remember my preference for document scripts");
    expect(control()).toHaveAttribute("aria-checked", "false");
    expect(screen.getByTestId("local-document-execution")).toHaveAttribute("data-allowed", "false");
    expect(notice()).toHaveAttribute("data-stored", "false");
    expect(notice()).toHaveAttribute("data-status", "pending");
    expect(notice()).toHaveAttribute("data-settings-revision", "0");
    expect(view.container.innerHTML).not.toContain("window-token");
    expect(view.container.innerHTML).not.toContain("profile-token");
    expect(ipc.save).not.toHaveBeenCalled();
    view.unmount();
    expect(ipc.stop).toHaveBeenCalledOnce();
  });

  it("focuses Cancel, wraps Tab in both directions, respects IME and returns to the original switch", async () => {
    const user = userEvent.setup();
    show();
    const field = await screen.findByRole("switch");
    field.focus();
    await user.keyboard(" ");
    expect(await screen.findByRole("dialog")).toHaveAccessibleName("Remember a preference for document scripts?");
    expect(cancel()).toHaveFocus();
    fireEvent.keyDown(cancel(), { key: "Tab", shiftKey: true });
    expect(confirm()).toHaveFocus();
    fireEvent.keyDown(confirm(), { key: "Tab" });
    expect(cancel()).toHaveFocus();
    fireEvent.keyDown(cancel(), { key: "Escape", isComposing: true });
    expect(cancel()).toHaveFocus();
    fireEvent.keyDown(cancel(), { key: "Escape" });
    await waitFor(() => expect(field).toHaveFocus());
    expect(field).toHaveAttribute("aria-checked", "false");
    expect(screen.queryByTestId("local-document-modified")).toBeNull();
    expect(ipc.save).not.toHaveBeenCalled();
  });

  it("shows only the confirmed selection and never grants execution on save, reload or direct switch-off", async () => {
    const saving = deferred<{ accepted: boolean; preference: DocumentPreference }>();
    ipc.save.mockReturnValueOnce(saving.promise);
    const view = show();
    await screen.findByRole("switch");
    await accept();
    await waitFor(() => expect(ipc.save).toHaveBeenCalledExactlyOnceWith(empty.revision, true, true));
    expect(control()).toHaveAttribute("aria-checked", "false");
    expect(control()).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByTestId("local-document-status")).toHaveTextContent("Saving");
    fireEvent.click(control());
    expect(ipc.save).toHaveBeenCalledOnce();
    ipc.read.mockResolvedValue(chosen);
    await notified();
    await act(async () => saving.resolve({ accepted: true, preference: chosen }));
    expect(control()).toHaveAttribute("aria-checked", "true");
    expect(notice()).toHaveAttribute("data-status", "pending");
    expect(notice()).toHaveAttribute("data-stored", "true");
    expect(screen.getByTestId("local-document-status")).toHaveTextContent("saved");
    expect(screen.getByTestId("local-document-modified")).toHaveTextContent("1 changed");
    expect(screen.getByTestId("local-document-execution")).toHaveAttribute("data-allowed", "false");
    view.unmount();
    show();
    expect(await screen.findByRole("switch")).toHaveAttribute("aria-checked", "true");
    expect(screen.getByTestId("local-document-execution")).toHaveTextContent("disabled");
    ipc.save.mockResolvedValueOnce({ accepted: true, preference: off });
    fireEvent.click(control());
    await waitFor(() => expect(control()).toHaveAttribute("aria-checked", "false"));
    expect(ipc.save).toHaveBeenLastCalledWith(chosen.revision, false, false);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(reset()).toBeDisabled();
  });

  it("resets only the document preference after an explicit scoped confirmation", async () => {
    ipc.read.mockResolvedValue(chosen);
    ipc.save.mockResolvedValue({ accepted: true, preference: off });
    show();
    await screen.findByRole("switch");
    const prompt = await start(reset());
    expect(prompt).toHaveTextContent("Web links, Markdown images, file associations and the application proxy stay unchanged.");
    expect(confirm()).toHaveFocus();
    fireEvent.click(cancel());
    await waitFor(() => expect(reset()).toHaveFocus());
    expect(ipc.save).not.toHaveBeenCalled();
    await accept(reset());
    await waitFor(() => expect(reset()).toBeDisabled());
    expect(ipc.save).toHaveBeenCalledExactlyOnceWith(chosen.revision, false, false);
    expect(screen.queryByTestId("local-document-modified")).toBeNull();
    expect(notice()).toHaveAttribute("data-settings-revision", "2");
  });

  it("clears a failed read only on explicit successful readback without replaying a write", async () => {
    ipc.read.mockRejectedValueOnce(new Error("private path"));
    show();
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not read");
    expect(screen.getByRole("alert")).not.toHaveTextContent("private");
    expect(screen.queryByRole("switch")).toBeNull();
    expect(reset()).toBeDisabled();
    fireEvent.click(screen.getByTestId("local-document-retry"));
    expect(await screen.findByRole("switch")).toHaveAttribute("aria-checked", "false");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(ipc.save).not.toHaveBeenCalled();
  });

  it.each(["failure", "conflict"])("retains a failed draft after %s and requests a new confirmation on retry", async reason => {
    if (reason === "failure") ipc.save.mockRejectedValueOnce(new Error("private failure"));
    else ipc.save.mockResolvedValueOnce({ accepted: false, preference: off });
    show();
    await screen.findByRole("switch");
    await accept();
    expect(await screen.findByRole("alert")).toHaveTextContent(reason === "failure" ? "Could not save" : "changed");
    expect(screen.getByTestId("local-document-draft")).toHaveTextContent("Unsaved choice");
    expect(control()).toHaveAttribute("aria-checked", "false");
    expect(screen.getByRole("alert")).not.toHaveTextContent("private");
    const retry = screen.getByTestId("local-document-retry");
    await start(retry);
    fireEvent.click(cancel());
    await waitFor(() => expect(retry).toHaveFocus());
    expect(ipc.save).toHaveBeenCalledOnce();
    await accept(retry);
    await waitFor(() => expect(control()).toHaveAttribute("aria-checked", "true"));
    expect(ipc.save).toHaveBeenLastCalledWith(reason === "failure" ? empty.revision : off.revision, true, true);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it.each(["invalid", "unreadable", "conflict", "no-source", "migrated"] as const)(
    "uses only current Core status %s even with a historical marker from a different profile", async migration => {
      const marker = JSON.stringify({ status: "migrated", revision: 99, owner: "other", version: 1, reasons: [] });
      localStorage.setItem("taomni.browser.localHtmlMigrated.v1", marker);
      ipc.read.mockResolvedValue({ ...off, revision: "document:122", migration });
      setLocale("zh-CN");
      show();
      expect(await screen.findByRole("switch")).toHaveAccessibleName("记住文档脚本偏好");
      expect(notice()).toHaveAttribute("data-status", migration);
      expect(notice()).toHaveAttribute("data-settings-revision", "122");
      expect(notice()).not.toHaveTextContent("coreDocuments.");
      expect(screen.getByTestId("local-document-offline")).toHaveTextContent("远程图片、脚本、样式表和网络连接均被阻止");
      expect(localStorage.getItem("taomni.browser.localHtmlMigrated.v1")).toBe(marker);
      expect(ipc.save).not.toHaveBeenCalled();
    },
  );

  it("ignores late reads, and discards review if the displayed generation changes", async () => {
    const initial = deferred<DocumentPreference>();
    ipc.read.mockReturnValueOnce(initial.promise);
    show();
    await notified();
    await act(async () => initial.resolve(chosen));
    expect(control()).toHaveAttribute("aria-checked", "false");
    await start();
    ipc.read.mockResolvedValueOnce({ ...empty, revision: "new-window:pending:0" });
    await notified();
    await act(async () => fireEvent.click(confirm()));
    expect(ipc.save).not.toHaveBeenCalled();
    expect(control()).toHaveAttribute("aria-checked", "false");
  });

  it("never submits an old window's confirmation after a Vault lock, unlock and fresh read", async () => {
    show();
    await screen.findByRole("switch");
    await start();
    act(() => useVaultStore.setState({ state: "locked", securityEpoch: 2, requiresUnlock: true }));
    expect(screen.queryByRole("switch")).toBeNull();
    expect(screen.getByTestId("file-open-local-html-settings")).toHaveTextContent("Unlock");
    ipc.read.mockResolvedValueOnce({ ...empty, revision: "new-window:pending:0" });
    act(() => useVaultStore.setState({ state: "unlocked", requiresUnlock: false, securityEpoch: 3 }));
    await screen.findByTestId("local-document-scripts");
    await act(async () => fireEvent.click(confirm()));
    expect(ipc.save).not.toHaveBeenCalled();
    expect(control()).toHaveAttribute("aria-checked", "false");
  });
});
