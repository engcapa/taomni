import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../lib/appDialogs";
import { setLocale } from "../../lib/i18n";
import type { AccessReceipt, AccessReply, LocalHtmlAccess } from "../../lib/openFile/localHtmlAccess";
import { deferred } from "../../lib/tests/pluginFrontendHarness";
import { useVaultStore } from "../../stores/vaultStore";
import { LocalDocumentAccess } from "./LocalDocumentAccess";

const ipc = vi.hoisted(() => ({ read: vi.fn(), listen: vi.fn(), save: vi.fn(), stop: vi.fn() }));
vi.mock("../../lib/openFile/localHtmlAccess", async original => ({
  ...await original<typeof import("../../lib/openFile/localHtmlAccess")>(),
  readLocalHtmlAccess: ipc.read, listenLocalHtmlAccess: ipc.listen, saveLocalHtmlAccess: ipc.save,
}));
const prior = useVaultStore.getState();
const all = { network: true, scripts: true, resources: true };
const off = { network: false, scripts: false, resources: false };
function receipt(revision: number, access: LocalHtmlAccess = all): AccessReceipt {
  return { revision: "main:profile:1:access:" + revision, access };
}
function show() {
  return render(<AppDialogProvider><LocalDocumentAccess /></AppDialogProvider>);
}
const control = (field: string) => screen.getByTestId("local-html-access-" + field);
const confirm = () => screen.getByTestId("confirm-dialog-confirm");
const cancel = () => screen.getByTestId("confirm-dialog-cancel");
const notified = () => act(async () => { ipc.listen.mock.calls.at(-1)![0](true); });
async function ready(field: keyof LocalHtmlAccess, value: boolean) {
  await waitFor(() => {
    expect(control(field)).toHaveAttribute("aria-checked", String(value));
    expect(control(field)).not.toHaveAttribute("aria-busy");
  });
}

beforeEach(() => {
  vi.resetAllMocks();
  setLocale("en");
  useVaultStore.setState({ state: "unlocked", securityEpoch: 1, requiresUnlock: false, transitionPending: false });
  ipc.read.mockResolvedValue(receipt(0));
  ipc.listen.mockResolvedValue(ipc.stop);
  ipc.save.mockImplementation(async (old: AccessReceipt, access: LocalHtmlAccess) => ({
    accepted: true, ...receipt(Number(old.revision.split(":").at(-1)) + 1, access),
  }));
});
afterEach(() => {
  cleanup();
  useVaultStore.setState(prior, true);
  setLocale("en");
});

describe("Access for explicitly opened local HTML", () => {
  it("reads committed choices before displaying any switch, then disables only the chosen right", async () => {
    const pending = deferred<AccessReceipt>();
    ipc.read.mockReturnValueOnce(pending.promise);
    const view = show();
    expect(screen.queryByRole("switch")).toBeNull();
    await act(async () => pending.resolve(receipt(0)));
    expect(screen.getAllByRole("switch")).toHaveLength(3);
    for (const key of Object.keys(all)) expect(control(key)).toHaveAttribute("aria-checked", "true");
    const saved = deferred<AccessReply>();
    ipc.save.mockReturnValueOnce(saved.promise);
    fireEvent.click(control("network"));
    for (const key of Object.keys(all)) expect(control(key)).toHaveAttribute("aria-disabled", "true");
    expect(control("network")).toHaveAttribute("aria-checked", "true");
    fireEvent.click(control("resources"));
    expect(ipc.save).toHaveBeenCalledExactlyOnceWith(receipt(0), { ...all, network: false }, false);
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => saved.resolve({ accepted: true, ...receipt(1, { ...all, network: false }) }));
    await ready("network", false);
    await ready("scripts", true);
    await ready("resources", true);
    expect(control("status")).toHaveTextContent("Saved");
    expect(view.container.innerHTML).not.toContain("main:profile:1");
    view.unmount();
    expect(ipc.stop).toHaveBeenCalledOnce();
  });

  it.each([true, false])("offline mode preserves the current local resource choice %s", async resources => {
    const before = receipt(2, { ...all, resources });
    ipc.read.mockResolvedValue(before);
    show();
    await ready("network", true);
    fireEvent.click(control("offline"));
    await ready("network", false);
    await ready("scripts", false);
    await ready("resources", resources);
    expect(control("offline")).toBeDisabled();
    expect(ipc.save).toHaveBeenCalledExactlyOnceWith(before, { ...off, resources }, false);
  });

  it.each(["network", "scripts", "resources"] as const)("confirms %s in the owning dialog, respecting Escape and restoring focus", async field => {
    const user = userEvent.setup();
    ipc.read.mockResolvedValue(receipt(1, off));
    show();
    await ready(field, false);
    control(field).focus();
    await user.keyboard(" ");
    expect(await screen.findByRole("dialog")).toHaveAccessibleName("Allow more access for local HTML?");
    expect(cancel()).toHaveFocus();
    fireEvent.keyDown(cancel(), { key: "Escape", isComposing: true });
    expect(cancel()).toHaveFocus();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(control(field)).toHaveFocus());
    await ready(field, false);
    expect(ipc.save).not.toHaveBeenCalled();
    await user.keyboard(" ");
    await screen.findByRole("dialog");
    fireEvent.click(confirm());
    await ready(field, true);
    expect(ipc.save).toHaveBeenCalledExactlyOnceWith(receipt(1, off), { ...off, [field]: true }, true);
  });

  it("retries only the user's change against a concurrent writer's new choices", async () => {
    const latest = receipt(1, { ...all, resources: false });
    ipc.save.mockResolvedValueOnce({ accepted: false, ...latest });
    show();
    await ready("network", true);
    fireEvent.click(control("network"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Another window");
    expect(control("draft")).toHaveTextContent("network");
    await ready("resources", false);
    await ready("network", true);
    fireEvent.click(control("retry"));
    await ready("network", false);
    expect(ipc.save).toHaveBeenLastCalledWith(latest, { ...off, scripts: true }, false);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("requires a new review after a notification or a lock while a grant is pending", async () => {
    ipc.read.mockResolvedValue(receipt(1, off));
    show();
    await ready("scripts", false);
    fireEvent.click(control("scripts"));
    await screen.findByRole("dialog");
    ipc.read.mockResolvedValue(receipt(2, { ...off, resources: true }));
    await notified();
    fireEvent.click(confirm());
    await ready("resources", true);
    await ready("scripts", false);
    expect(ipc.save).not.toHaveBeenCalled();
    fireEvent.click(control("scripts"));
    await screen.findByRole("dialog");
    act(() => useVaultStore.setState({ state: "locked", securityEpoch: 2, requiresUnlock: true }));
    expect(screen.queryByRole("switch")).toBeNull();
    const button = screen.queryByTestId("confirm-dialog-confirm");
    if (button) fireEvent.click(button);
    act(() => useVaultStore.setState({ state: "unlocked", securityEpoch: 3, requiresUnlock: false }));
    await ready("scripts", false);
    expect(ipc.save).not.toHaveBeenCalled();
  });

  it("keeps failed writes visible and checks for missed notifications before retry", async () => {
    ipc.read.mockRejectedValueOnce(new Error("bad profile"));
    show();
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not check");
    expect(screen.queryByRole("switch")).toBeNull();
    fireEvent.click(control("retry"));
    await ready("resources", true);
    ipc.save.mockRejectedValueOnce(new Error("connection lost after commit"));
    fireEvent.click(control("resources"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not confirm");
    await ready("resources", true);
    ipc.read.mockResolvedValue(receipt(1, { ...all, resources: false }));
    await notified();
    await ready("resources", false);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(ipc.save).toHaveBeenCalledTimes(1);
  });
});
