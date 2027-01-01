import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setLocale } from "../../lib/i18n";
import { ModuleMfaUpgrade } from "./ModuleMfaUpgrade";

const ipc = vi.hoisted(() => ({
  getMfaMigrationResult: vi.fn(),
  migrateMfaAndRestart: vi.fn(),
}));

vi.mock("../../lib/ipc/plugin", () => ipc);

beforeEach(() => {
  vi.resetAllMocks();
  setLocale("en");
  ipc.getMfaMigrationResult.mockResolvedValue(null);
});

afterEach(cleanup);

it("clears a refused password and submits the retry once while restart is pending", async () => {
  ipc.migrateMfaAndRestart.mockRejectedValueOnce("VAULT_BAD_PASSWORD");
  ipc.migrateMfaAndRestart.mockResolvedValueOnce(undefined);
  render(<ModuleMfaUpgrade eligible />);
  expect(screen.getByTestId("module-upgrade-mfa-card")).toBeInTheDocument();
  expect(screen.getByTestId("module-upgrade-mfa-title")).toHaveTextContent("Migrate legacy MFA accounts");
  expect(screen.getByTestId("module-upgrade-mfa-subtitle")).toHaveTextContent("original Vault master password");
  fireEvent.click(screen.getByTestId("module-upgrade-mfa-open"));
  const submit = screen.getByTestId("module-upgrade-mfa-submit");
  expect(submit).toBeDisabled();
  fireEvent.change(screen.getByTestId("module-upgrade-mfa-archive"), { target: { value: "/modules/mfa.taomni-plugin" } });
  fireEvent.change(screen.getByTestId("module-upgrade-mfa-signature"), { target: { value: "/modules/mfa.minisig" } });
  const password = screen.getByTestId("module-upgrade-mfa-password");
  fireEvent.input(password, { target: { value: "wrong" } });
  fireEvent.click(submit);
  expect(await screen.findByRole("alert")).toHaveTextContent("Incorrect Vault password");
  expect(password).toHaveValue("");
  expect(submit).toBeDisabled();
  fireEvent.input(password, { target: { value: " original password " } });
  const form = screen.getByTestId("module-upgrade-mfa-form");
  fireEvent.submit(form);
  fireEvent.submit(form);
  expect(ipc.migrateMfaAndRestart).toHaveBeenCalledTimes(2);
  expect(ipc.migrateMfaAndRestart).toHaveBeenLastCalledWith("/modules/mfa.taomni-plugin", "/modules/mfa.minisig", " original password ");
  expect(password).toHaveValue("");
  expect(submit).toBeDisabled();
});

it("reports success after the last pending MFA candidate disappears", async () => {
  ipc.getMfaMigrationResult.mockResolvedValue("complete");
  render(<ModuleMfaUpgrade eligible={false} />);
  expect(await screen.findByRole("status")).toHaveTextContent("MFA migration completed.");
  expect(screen.getByTestId("module-upgrade-mfa-card")).toBeInTheDocument();
  expect(screen.queryByTestId("module-upgrade-mfa-title")).toBeNull();
  expect(screen.queryByTestId("module-upgrade-mfa-open")).toBeNull();
});

it("uses the installed signed module after requesting the original Vault password", () => {
  ipc.migrateMfaAndRestart.mockResolvedValue(undefined);
  render(<ModuleMfaUpgrade eligible installed />);
  fireEvent.click(screen.getByTestId("module-upgrade-mfa-open"));
  expect(screen.queryByTestId("module-upgrade-mfa-archive")).toBeNull();
  expect(screen.queryByTestId("module-upgrade-mfa-signature")).toBeNull();
  const submit = screen.getByTestId("module-upgrade-mfa-submit");
  expect(submit).toBeDisabled();
  fireEvent.input(screen.getByTestId("module-upgrade-mfa-password"), { target: { value: "original password" } });
  expect(submit).toBeEnabled();
  fireEvent.submit(screen.getByTestId("module-upgrade-mfa-form"));
  expect(ipc.migrateMfaAndRestart).toHaveBeenCalledWith(undefined, undefined, "original password");
});

function startInstalledMigration() {
  render(<><ModuleMfaUpgrade eligible installed /><button>Other setting</button></>);
  fireEvent.click(screen.getByTestId("module-upgrade-mfa-open"));
  const password = screen.getByTestId("module-upgrade-mfa-password");
  const submit = screen.getByTestId("module-upgrade-mfa-submit");
  fireEvent.input(password, { target: { value: "temporary input" } });
  submit.focus();
  fireEvent.click(submit);
  return { password, submit };
}

it("restores the cleared field after cancelling document review without showing an IPC code", async () => {
  ipc.migrateMfaAndRestart.mockRejectedValueOnce(new Error("browser-exit-cancelled"));
  const { password, submit } = startInstalledMigration();
  await waitFor(() => expect(password).toBeEnabled());
  expect(screen.queryByRole("alert")).toBeNull();
  expect(password).toHaveFocus();
  expect(password).toHaveValue("");
  expect(submit).toBeDisabled();
  expect(ipc.migrateMfaAndRestart).toHaveBeenCalledOnce();
  fireEvent.input(password, { target: { value: "second input" } });
  expect(submit).toBeEnabled();
});

it.each([
  ["en", "A window did not confirm its current documents."],
  ["zh-CN", "有窗口尚未确认当前文档状态。"],
] as const)("explains stale document review in %s without labeling the password as incorrect", async (locale, message) => {
  setLocale(locale);
  ipc.migrateMfaAndRestart.mockRejectedValueOnce("browser-exit-stale");
  const { password } = startInstalledMigration();
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent(message);
  expect(alert).not.toHaveTextContent("browser-exit");
  expect(password).not.toHaveAttribute("aria-invalid");
  expect(password).toHaveFocus();
});

it("links a rejected password to its feedback until the next edit", async () => {
  ipc.migrateMfaAndRestart.mockRejectedValueOnce("VAULT_BAD_PASSWORD");
  const { password } = startInstalledMigration();
  const alert = await screen.findByRole("alert");
  expect(password).toHaveAttribute("aria-invalid", "true");
  expect(alert.id).not.toBe("");
  expect(password).toHaveAttribute("aria-describedby", alert.id);
  expect(password).toHaveFocus();
  fireEvent.input(password, { target: { value: "replacement" } });
  expect(password).not.toHaveAttribute("aria-invalid");
  expect(password).not.toHaveAttribute("aria-describedby");
  expect(screen.queryByRole("alert")).toBeNull();
});

it("keeps the current focus when a late package failure arrives in the background", async () => {
  let refuse!: (error: Error) => void;
  ipc.migrateMfaAndRestart.mockReturnValueOnce(new Promise<void>((_, reject) => { refuse = reject; }));
  const { password } = startInstalledMigration();
  expect(password).toBeDisabled();
  const other = screen.getByText("Other setting");
  other.focus();
  await act(async () => refuse(new Error("invalid signature")));
  expect(screen.getByRole("alert")).toHaveTextContent("invalid signature");
  expect(password).toBeEnabled();
  expect(other).toHaveFocus();
});

it("keeps the originating package paths intact and clears old signature errors after cancellation", async () => {
  ipc.migrateMfaAndRestart.mockRejectedValueOnce("invalid signature").mockRejectedValueOnce("browser-exit-cancelled");
  render(<ModuleMfaUpgrade eligible />);
  fireEvent.click(screen.getByTestId("module-upgrade-mfa-open"));
  const archive = screen.getByTestId("module-upgrade-mfa-archive");
  const signature = screen.getByTestId("module-upgrade-mfa-signature");
  const password = screen.getByTestId("module-upgrade-mfa-password");
  const submit = screen.getByTestId("module-upgrade-mfa-submit");
  fireEvent.change(archive, { target: { value: "/original/a.taomni-plugin" } });
  fireEvent.change(signature, { target: { value: "/original/b.minisig" } });
  fireEvent.input(password, { target: { value: "first input" } });
  fireEvent.click(submit);
  expect(await screen.findByRole("alert")).toHaveTextContent("invalid signature");
  expect(password).toHaveFocus();
  fireEvent.input(password, { target: { value: "second input" } });
  fireEvent.click(submit);
  await waitFor(() => expect(password).toBeEnabled());
  expect(password).toHaveValue("");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(archive).toHaveValue("/original/a.taomni-plugin");
  expect(signature).toHaveValue("/original/b.minisig");
  expect(ipc.migrateMfaAndRestart).toHaveBeenLastCalledWith("/original/a.taomni-plugin", "/original/b.minisig", "second input");
});

it("shows a recoverable document failure when another window times out", async () => {
  ipc.migrateMfaAndRestart.mockRejectedValueOnce(new Error("browser-exit-window-timeout"));
  const { password } = startInstalledMigration();
  expect(await screen.findByRole("alert")).toHaveTextContent("Check your open windows and try again.");
  expect(password).toHaveValue("");
  expect(password).toHaveFocus();
});
