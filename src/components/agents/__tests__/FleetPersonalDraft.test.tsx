import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { signalPluginRegistryChanged } from "../../../lib/pluginRegistryEvents";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
import { applyDraft, draftAddress, draftSubject, draftText, reviewDraft, type DraftOffer } from "../../../lib/orchestration/personalDraft";
import { localVersion, type AccountList, type MailCommand } from "../../../lib/orchestration/personalMail";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const endpoint = "orchestration_personal_mail";
const url = window.location.href;
const locale = getLocale();
const id = (name: string) => screen.getByTestId("fleet-personal-" + name);
const click = (name: string) => fireEvent.click(id(name));
const change = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const calls = (): MailCommand[] => invoke.mock.calls.filter(([name]) => name === endpoint).map(([, args]) => args.request.command);
const actions = () => calls().map((call) => call.type);
const confirm = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=personal-mail");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setLocale(locale);
  window.history.replaceState({}, "", url);
  vault.setState(vault.getInitialState(), true);
});

async function choose() {
  const selection = await screen.findByTestId("fleet-personal-account") as HTMLSelectElement;
  expect(selection).toHaveFocus();
  expect(selection.options[1].text).toBe("Local sample");
  change("account", selection.options[1].value);
}
async function open(loss = false) {
  if (loss) window.history.replaceState({}, "", "/?fleetFixture=personal-mail&draftLoss=1");
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  const opener = await screen.findByTestId("fleet-personal-open");
  expect(actions()).toEqual([]);
  opener.focus();
  click("open");
  await choose();
  click("draft");
  await screen.findByTestId("fleet-draft-recipient");
}

const get = (name: string) => screen.getByTestId("fleet-draft-" + name);
const press = (name: string) => fireEvent.click(get(name));
const fill = (name: string, value: string) => fireEvent.change(get(name), { target: { value } });
const message = { mode: "save" as const, to: "review@example.test", subject: "Check invitation", text: "Date\nPlace" };
function write() {
  fill("recipient", message.to);
  fill("subject", message.subject);
  fill("text", message.text);
}
const dismiss = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-cancel"));

it("binds the visible account, handles IME, retires a declined plan and saves the new text once", async () => {
  await open();
  expect(get("scope")).toHaveTextContent("Local sample");
  expect(get("recipient")).toHaveFocus();
  expect(screen.queryByTestId("fleet-personal-account")).toBeNull();
  press("review");
  expect(get("recipient")).toHaveAttribute("aria-invalid", "true");
  expect(get("invalid")).toHaveTextContent("required");
  write();
  for (const keys of [{ isComposing: true }, { keyCode: 229 }, { shiftKey: true }, { repeat: true }]) {
    fireEvent.keyDown(get("text"), { key: "Enter", ctrlKey: true, ...keys });
  }
  fireEvent.keyDown(get("text"), { key: "Enter" });
  fireEvent.keyDown(get("text"), { key: "Escape", isComposing: true });
  expect(actions()).toEqual(["accounts", "draftStatus"]);
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  fireEvent.keyDown(get("text"), { key: "Enter", ctrlKey: true });
  const question = await screen.findByTestId("confirm-dialog-message");
  for (const term of [message.to, message.subject, "Date Place", "Local sample", "No upload"]) {
    expect(question).toHaveTextContent(term);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(get("text")).toBeDisabled();
  await dismiss();
  await screen.findByTestId("fleet-draft-declined");
  expect(get("text")).toHaveValue(message.text);
  expect(get("review")).toHaveFocus();
  expect(actions()).toEqual(["accounts", "draftStatus", "reviewDraft", "dismissDraft"]);
  fill("text", "New place");
  fireEvent.keyDown(get("subject"), { key: "Enter" });
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("New place");
  await confirm();
  expect(await screen.findByTestId("fleet-draft-result")).toHaveTextContent("Draft saved and verified");
  expect(screen.queryByTestId("fleet-draft-recipient")).toBeNull();
  expect(get("again")).toHaveFocus();
  expect(JSON.stringify(fleet.getState())).not.toContain(message.to);
  const saves = calls().filter((c) => c.type === "saveDraft");
  expect(saves).toEqual([{ type: "saveDraft", review: expect.any(String), confirmed: true }]);
  const retired = calls()[3];
  if (retired.type !== "dismissDraft" || saves[0].type !== "saveDraft") throw new Error("Missing draft decisions");
  expect(saves[0].review).not.toEqual(retired.review);
  press("close");
  await waitFor(() => expect(id("open")).toHaveFocus());
});

it("discards only after a separate decision and clears a pending review on Vault lock", async () => {
  await open();
  write();
  fireEvent.keyDown(get("text"), { key: "Escape" });
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("Closing removes");
  await dismiss();
  await waitFor(() => expect(get("text")).toHaveFocus());
  expect(get("subject")).toHaveValue(message.subject);
  press("close");
  await confirm();
  await waitFor(() => expect(id("open")).toHaveFocus());
  expect(actions()).toEqual(["accounts", "draftStatus", "clear"]);
  click("open");
  await choose();
  click("draft");
  await screen.findByTestId("fleet-draft-text");
  expect(get("text")).toHaveValue("");
  write();
  press("review");
  await screen.findByTestId("confirm-dialog-message");
  act(() => vault.setState({ transitionPending: true }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(screen.queryByTestId("fleet-draft-modal")).toBeNull();
  expect(actions()).not.toContain("saveDraft");
});

it("checks a lost receipt independently without offering another save or reusing the original content", async () => {
  await open(true);
  write();
  press("review");
  await confirm();
  expect(await screen.findByTestId("fleet-draft-result")).toHaveTextContent("could not be verified");
  press("again");
  await choose();
  click("draft");
  expect(await screen.findByTestId("fleet-draft-scope")).toHaveTextContent("no verified receipt");
  expect(screen.queryByTestId("fleet-draft-text")).toBeNull();
  expect(get("review")).toHaveFocus();
  press("review");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("does not edit or retry");
  await confirm();
  expect(await screen.findByTestId("fleet-draft-result")).toHaveTextContent("matches the original");
  expect(actions().filter((n) => n === "saveDraft")).toHaveLength(1);
  expect(actions().filter((n) => n === "inspectDraft")).toHaveLength(1);
  expect(calls().filter((n) => n.type === "reviewDraft").at(-1)).toMatchObject({ draft: { mode: "inspect" } });
  press("again");
  await choose();
  click("draft");
  expect(await screen.findByTestId("fleet-draft-text")).toHaveValue("");
});

it("does not leak an editor or an in-flight result after module disable or generation change", async () => {
  await open();
  write();
  press("review");
  await screen.findByTestId("confirm-dialog-message");
  let resolve!: (value: unknown) => void;
  const response = new Promise<unknown>((done) => { resolve = done; });
  const inner = invoke.getMockImplementation()!;
  invoke.mockImplementation((cmd, args) => args?.request?.command?.type === "saveDraft" ? response : inner(cmd, args));
  await confirm();
  await waitFor(() => expect(actions()).toContain("saveDraft"));
  act(() => signalPluginRegistryChanged("mail"));
  await waitFor(() => expect(screen.queryByTestId("fleet-draft-modal")).toBeNull());
  act(() => fleet.setState({ generation: "another" }));
  await act(async () => { resolve({ status: "saved" }); });
  expect(screen.queryByTestId("fleet-draft-result")).toBeNull();
  expect(actions()).toContain("clear");
});

it("rejects hidden effects, stale, extra or mismatched approval and receipt fields", async () => {
  expect(draftAddress(message.to)).toBe(true);
  for (const value of ["a..b@test.invalid", "a@b", "a@-b.net", "A <a@b.net>", "a@b.net\nX", "a@b.com,x@y.com"]) {
    expect(draftAddress(value)).toBe(false);
  }
  for (const value of [" ", "token=test", "\u202e", "<script>", "ghp_abcdefghijklmn", "https://example.test"]) {
    expect(draftSubject(value)).toBe(false);
    expect(draftText(value)).toBe(false);
  }
  expect(draftText("中".repeat(2731))).toBe(false);
  const binding = { context: crypto.randomUUID(), generation: "gen" };
  const account = { name: "Local", accountRef: crypto.randomUUID(), calendar: false };
  const list: AccountList = { context: binding.context, accounts: [account], expiresAtMs: Date.now() + 120000, version: localVersion };
  const plan: DraftOffer = {
    review: crypto.randomUUID(), context: list.context, version: localVersion, name: account.name,
    accountRef: account.accountRef, expiresAtMs: Date.now() + 50000, draft: message, action: "mail.draft",
  };
  const receipt = { review: plan.review, context: plan.context, accountRef: plan.accountRef, expiresAtMs: plan.expiresAtMs,
    action: plan.action, status: "saved" };
  for (const patch of [{ name: "Other" }, { context: "other" }, { draft: { ...message, text: "different" } },
    { draft: { ...message, bcc: ["receiver@example.test"] } }, { expiresAtMs: Date.now() - 1 }, { id: "private" }]) {
    invoke.mockResolvedValueOnce({ ...plan, ...patch });
    await expect(reviewDraft(binding, list, account.accountRef, message)).rejects.toThrow();
  }
  for (const patch of [{ status: "matched" }, { review: crypto.randomUUID() }, { expiresAtMs: Date.now() - 1 },
    { accountRef: crypto.randomUUID() }, { draft: message }, { action: "mail.send" }]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...patch });
    await expect(applyDraft(binding, plan)).rejects.toThrow();
  }
});

it("keeps read-only mail available when the installed host does not declare local drafts", async () => {
  const settings = { maxConcurrentSlots: 3, activeSlots: 0, personalMail: true, personalDraft: true };
  expect(localCapabilities(["personal.draft"], "other", settings)).not.toContain("personal.draft");
  expect(localCapabilities(["personal.draft"], "main", { ...settings, personalMail: false })).not.toContain("personal.draft");
  expect(localCapabilities(["personal.draft"], "main", { ...settings, personalDraft: false })).not.toContain("personal.draft");
  window.history.replaceState({}, "", "/?fleetFixture=personal-mail&drafts=off");
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-personal-open");
  click("open");
  await choose();
  expect(screen.queryByTestId("fleet-personal-draft")).toBeNull();
  change("query", "River");
  expect(id("confirm")).toBeEnabled();
  expect(actions()).toEqual(["accounts"]);
});
