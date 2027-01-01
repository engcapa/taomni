import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../lib/appDialogs";
import { setLocale } from "../../lib/i18n";
import { localHtmlMailIpc as ipc, type MailHtmlPermission as Permission } from "../../lib/ipc/localHtmlMail";
import { isTauriRuntime } from "../../lib/runtime";
import { MailHtmlPermission } from "./MailHtmlPermission";

vi.mock("../../lib/runtime", async importOriginal => ({
  ...await importOriginal<typeof import("../../lib/runtime")>(), isTauriRuntime: vi.fn(),
}));
vi.mock("../../lib/ipc/localHtmlMail", () => ({
  localHtmlMailIpc: { read: vi.fn(), listen: vi.fn(), revoke: vi.fn() },
}));

const review = (changes: Partial<Permission> = {}) => ({
  lease: { label: "main", instance: "original" },
  permission: { scope: null, active: false, pending: false, revision: "r1", ...changes },
});
const persistent = review({ scope: "persistent", active: true });
const read = vi.mocked(ipc.read);
const revoke = vi.mocked(ipc.revoke);
const stop = vi.fn();
const section = () => screen.getByTestId("mail-html-permission");
const status = () => screen.getByTestId("mail-html-state");
const refresh = () => screen.getByTestId("mail-html-refresh");
const withdraw = () => screen.getByTestId("mail-html-revoke");
const wake = () => vi.mocked(ipc.listen).mock.calls[0][0]();
const show = () => render(<AppDialogProvider><MailHtmlPermission /></AppDialogProvider>);

beforeEach(() => {
  vi.resetAllMocks();
  setLocale("en");
  vi.mocked(isTauriRuntime).mockReturnValue(true);
  vi.mocked(ipc.listen).mockResolvedValue(stop);
  read.mockResolvedValue(persistent);
  revoke.mockResolvedValue(undefined);
});
afterEach(() => { cleanup(); vi.useRealTimers(); });

describe("Mail HTML access in File opening settings", () => {
  it.each([
    [review(), "No access.", false],
    [review({ active: true }), "Allowed for this attachment only.", true],
    [review({ pending: true }), "Waiting for a decision", true],
    [review({ scope: "session" }), "Allowed for this app session.", true],
    [persistent, "Allowed until revoked.", true],
  ] as const)("renders %j without providing a way to grant permission", async (target, message, canWithdraw) => {
    read.mockResolvedValue(target);
    show();
    await waitFor(() => expect(status()).toHaveTextContent(message));
    expect(section()).toHaveAccessibleName("Mail HTML attachments");
    expect(section()).toHaveTextContent("Browser permissions do not apply.");
    expect(screen.getAllByRole("button")).toEqual([refresh(), withdraw()]);
    if (canWithdraw) expect(withdraw()).toBeEnabled();
    else expect(withdraw()).toBeDisabled();
    expect(revoke).not.toHaveBeenCalled();
  });

  it("explains browser limitations in Chinese and disables revoke without a sample", async () => {
    read.mockResolvedValue(review());
    setLocale("zh-CN");
    vi.mocked(isTauriRuntime).mockReturnValue(false);
    show();
    await waitFor(() => expect(status()).toHaveTextContent("尚未授权。"));
    expect(section()).toHaveAccessibleName("邮件 HTML 附件");
    expect(section()).toHaveTextContent("仅桌面应用支持审批。");
    expect(withdraw()).toBeDisabled();
    expect(ipc.listen).not.toHaveBeenCalled();
    expect(revoke).not.toHaveBeenCalled();
  });

  it("keeps the destructive dialog in the current window with cancel as the default and restores focus", async () => {
    show();
    await waitFor(() => expect(withdraw()).toBeEnabled());
    withdraw().focus();
    fireEvent.click(withdraw());
    const cancel = await screen.findByTestId("confirm-dialog-cancel");
    const confirm = screen.getByTestId("confirm-dialog-confirm");
    await waitFor(() => expect(cancel).toHaveFocus());
    fireEvent.keyDown(cancel, { key: "Escape", isComposing: true });
    expect(cancel).toHaveFocus();
    fireEvent.keyDown(cancel, { key: "Tab", shiftKey: true });
    expect(confirm).toHaveFocus();
    fireEvent.keyDown(confirm, { key: "Tab" });
    expect(cancel).toHaveFocus();
    fireEvent.keyDown(cancel, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(withdraw()).toHaveFocus();
    expect(revoke).not.toHaveBeenCalled();
    expect(status()).toHaveTextContent("Allowed until revoked.");
  });

  it("binds confirmation to the original window and revision after a concurrent change", async () => {
    show();
    await waitFor(() => expect(withdraw()).toBeEnabled());
    fireEvent.click(withdraw());
    const confirm = await screen.findByTestId("confirm-dialog-confirm");
    read.mockResolvedValue(review({ scope: "session", revision: "new" }));
    revoke.mockRejectedValueOnce({ detailId: "mail-permission-changed" });
    act(wake);
    expect(read).toHaveBeenCalledOnce();
    fireEvent.click(confirm);
    await waitFor(() => expect(status()).toHaveTextContent("Allowed for this app session."));
    expect(screen.getByRole("alert")).toHaveTextContent("Mail permission changed");
    expect(revoke).toHaveBeenCalledExactlyOnceWith(persistent);
    expect(withdraw()).toBeEnabled();
  });

  it.each([
    ["mail-permission-storage", "Mail permission storage is unavailable."],
    ["preview-locked", "Unlock the Vault"],
  ])("gives a specific recovery action for %s without exposing internal details", async (detailId, label) => {
    read.mockRejectedValueOnce({ detailId, message: "/private/path.htm" });
    show();
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(label);
    expect(alert).not.toHaveTextContent("/private");
    expect(withdraw()).toBeDisabled();
    expect(refresh()).toBeEnabled();
    fireEvent.click(refresh());
    await waitFor(() => expect(withdraw()).toBeEnabled());
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("recovers from a private read error and rechecks after a successful single revoke", async () => {
    read.mockRejectedValueOnce(new Error("/private/Mail/secret.htm"));
    show();
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Could not read Mail permission.");
    expect(alert).not.toHaveTextContent("secret.htm");
    expect(withdraw()).toBeDisabled();
    fireEvent.click(refresh());
    await waitFor(() => expect(withdraw()).toBeEnabled());
    expect(screen.queryByRole("alert")).toBeNull();
    expect(status()).toHaveTextContent("Permission refreshed.");
    read.mockResolvedValue(review({ revision: "new" }));
    let finish!: () => void;
    revoke.mockReturnValueOnce(new Promise(done => { finish = done; }));
    fireEvent.click(withdraw());
    fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
    await waitFor(() => expect(revoke).toHaveBeenCalledOnce());
    expect(withdraw()).toBeDisabled();
    expect(refresh()).toBeDisabled();
    fireEvent.click(withdraw());
    await act(async () => { finish(); });
    await waitFor(() => expect(status()).toHaveTextContent("No access."));
    expect(withdraw()).toBeDisabled();
    expect(refresh()).toBeEnabled();
    expect(refresh()).toHaveFocus();
    expect(revoke).toHaveBeenCalledExactlyOnceWith(persistent);
  });

  it("discards a late read, detaches listeners and never acts on an unmounted confirmation", async () => {
    let delayed!: (value: ReturnType<typeof review>) => void;
    read.mockReturnValueOnce(new Promise(done => { delayed = done; }));
    const view = show();
    act(wake);
    await waitFor(() => expect(withdraw()).toBeEnabled());
    await act(async () => { delayed(review()); });
    expect(status()).toHaveTextContent("Allowed until revoked.");
    fireEvent.click(withdraw());
    await screen.findByTestId("confirm-dialog-confirm");
    view.rerender(<AppDialogProvider><p>Closed</p></AppDialogProvider>);
    expect(stop).toHaveBeenCalledOnce();
    await act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
    act(wake);
    expect(read).toHaveBeenCalledTimes(2);
    expect(revoke).not.toHaveBeenCalled();
  });

  it("delays localized progress and keeps it visible for at least 300 ms", async () => {
    vi.useFakeTimers();
    let finish!: (value: ReturnType<typeof review>) => void;
    read.mockReturnValueOnce(new Promise(done => { finish = done; }));
    show();
    await act(async () => { vi.advanceTimersByTime(149); });
    expect(status()).toBeEmptyDOMElement();
    await act(async () => { vi.advanceTimersByTime(1); });
    expect(status()).toHaveTextContent("Checking Mail permission…");
    await act(async () => { finish(review()); });
    await act(async () => { vi.advanceTimersByTime(299); });
    expect(refresh()).toBeDisabled();
    await act(async () => { vi.advanceTimersByTime(1); });
    expect(refresh()).toBeEnabled();
    expect(status()).toHaveTextContent("No access.");
  });
});
