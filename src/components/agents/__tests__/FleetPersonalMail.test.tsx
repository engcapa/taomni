import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { signalPluginRegistryChanged } from "../../../lib/pluginRegistryEvents";
import { localCapabilities } from "../../../lib/orchestration/localPlan";
import { matchesAgenda, reviewAgenda, runAgenda, type AgendaPage, type AgendaReview } from "../../../lib/orchestration/personalAgenda";
import {
  localAccounts, matchesResults, readLocalMessage, reviewLocal, runLocal, validLookup,
  type MailCommand, type MailReview, type MailResults,
} from "../../../lib/orchestration/personalMail";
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
async function open() {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  const opener = await screen.findByTestId("fleet-personal-open");
  expect(actions()).toEqual([]);
  opener.focus();
  click("open");
  await choose();
}

it("scopes keyboard submission to the chosen folder, cancels safely and clears search text before closing", async () => {
  await open();
  change("query", "River");
  expect(id("confirm")).toBeEnabled();
  fireEvent.keyDown(id("query"), { key: "Enter", isComposing: true });
  fireEvent.keyDown(id("query"), { key: "Enter", keyCode: 229 });
  fireEvent.keyDown(id("query"), { key: "Escape", isComposing: true });
  expect(id("query")).toHaveValue("River");
  expect(actions()).toEqual(["accounts"]);
  fireEvent.keyDown(id("query"), { key: "Escape" });
  expect(id("query")).toHaveValue("");
  expect(id("confirm")).toBeDisabled();
  change("folder", "../INBOX");
  change("query", "River");
  expect(id("confirm")).toBeDisabled();
  change("folder", "INBOX");
  fireEvent.keyDown(id("folder"), { key: "Enter" });
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const term of ["River", "INBOX", "Local sample", "0.1.61", "32"]) expect(dialog).toHaveTextContent(term);
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await screen.findByTestId("fleet-personal-notice")).toHaveTextContent("cancelled");
  expect(actions()).toEqual(["accounts", "review", "clear"]);
  expect(id("again")).toHaveFocus();
  click("close");
  await waitFor(() => expect(id("open")).toHaveFocus());
});

it("keeps subjects and contacts separate and never stores search text or results in shared state", async () => {
  await open();
  change("query", "River");
  click("confirm");
  await confirm();
  expect(await screen.findByTestId("fleet-personal-results")).toHaveTextContent("River research notes");
  expect(id("results")).toHaveTextContent("omitted");
  expect(id("results")).not.toHaveTextContent("@example.org");
  expect(calls()[2]).toEqual({ type: "run", review: expect.any(String), confirmed: true });
  click("again");
  await choose();
  change("query", "previous");
  change("action", "contacts.search");
  expect(id("query")).toHaveValue("");
  expect(screen.queryByTestId("fleet-personal-folder")).toBeNull();
  change("query", "river");
  click("confirm");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("8 matching names");
  expect(screen.getByTestId("confirm-dialog-message")).not.toHaveTextContent("INBOX");
  await confirm();
  expect(await screen.findByTestId("fleet-personal-results")).toHaveTextContent("river@example.org");
  expect(JSON.stringify(fleet.getState())).not.toContain("river@example.org");
  expect(actions()).toEqual(["accounts", "review", "run", "clear", "accounts", "review", "run"]);
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-personal-open")).toBeNull();
  expect(screen.queryByText("river@example.org")).toBeNull();
  expect(actions().at(-1)).toBe("clear");
  act(() => vault.setState({ transitionPending: false, securityEpoch: 2 }));
  expect(id("open")).toBeEnabled();
  expect(screen.queryByTestId("fleet-personal-modal")).toBeNull();
});

it("withdraws a pending personal confirmation on authority loss and ignores late results from the old window", async () => {
  await open();
  change("query", "River");
  click("confirm");
  await screen.findByTestId("confirm-dialog-message");
  act(() => fleet.setState({ generation: "new" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(actions()).toEqual(["accounts", "review", "clear"]);
  expect(screen.queryByTestId("fleet-personal-modal")).toBeNull();
});

it("revokes a confirmation on registry invalidation and requires fresh enabled-module evidence to return", async () => {
  await open();
  change("query", "River");
  click("confirm");
  await screen.findByTestId("confirm-dialog-message");
  act(() => signalPluginRegistryChanged("other"));
  expect(screen.getByTestId("confirm-dialog-message")).toBeInTheDocument();
  window.history.replaceState({}, "", "/?fleetFixture=run-tools");
  act(() => signalPluginRegistryChanged("mail"));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  await waitFor(() => expect(fleet.getState().loading).toBe(false));
  expect(screen.queryByTestId("fleet-personal-open")).toBeNull();
  expect(actions()).toEqual(["accounts", "review", "clear"]);
  window.history.replaceState({}, "", "/?fleetFixture=personal-mail");
  act(() => signalPluginRegistryChanged());
  expect(await screen.findByTestId("fleet-personal-open")).toBeEnabled();
  expect(screen.queryByTestId("fleet-personal-modal")).toBeNull();
});

it("cancels a pending RPC on close and ignores its late completion after reopening", async () => {
  let resolve: () => void = () => {};
  const pending = new Promise<void>((finish) => { resolve = finish; });
  invoke.mockImplementation(async (name, args) => {
    const reply = await invokeOrchestration(name, args);
    if (name === endpoint && args.request.command.type === "run") await pending;
    return reply;
  });
  await open();
  change("query", "River");
  click("confirm");
  await confirm();
  await waitFor(() => expect(actions().at(-1)).toBe("run"));
  click("close");
  expect(actions().at(-1)).toBe("clear");
  click("open");
  await choose();
  await act(async () => resolve());
  expect(id("query")).toHaveValue("");
  expect(screen.queryByTestId("fleet-personal-results")).toBeNull();
});

it("rejects extra transport fields, unapproved accounts, operation mismatches and injected or expired hits", async () => {
  const binding = { context: crypto.randomUUID(), generation: "g" };
  const accountRef = crypto.randomUUID();
  const expiresAtMs = Date.now() + 59000;
  const lookup = { accountRef, query: "River", folder: "INBOX", prepareBody: false, action: "mail.search" } as const;
  const review: MailReview = { ...lookup, context: binding.context, expiresAtMs, version: "0.1.61", name: "A", review: crypto.randomUUID() };
  const result: MailResults = { context: binding.context, action: lookup.action, expiresAtMs, review: review.review,
    page: { items: [{ subject: "RIVER" }], limited: false } };
  const list = { context: binding.context, expiresAtMs, version: review.version, accounts: [{ accountRef, name: "A", calendar: true }] };
  invoke.mockResolvedValueOnce({ ...list, hostPath: "private" });
  await expect(localAccounts(binding)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...review, folder: "Sent" });
  await expect(reviewLocal(binding, list, lookup)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...result, review: crypto.randomUUID() });
  await expect(runLocal(binding, review)).rejects.toThrow();
  expect(matchesResults(result, review)).toBe(true);
  for (const items of [[{ subject: "River", body: "private" }], [{ subject: "unrelated" }],
    [{ subject: "River\u202e" }], [{ subject: "River token=abcd" }], Array(33).fill({ subject: "River" })]) {
    expect(matchesResults({ ...result, page: { items, limited: true } }, review)).toBe(false);
  }
  const past = Date.now() - 1;
  expect(matchesResults({ ...result, expiresAtMs: past }, { ...review, expiresAtMs: past })).toBe(false);
  for (const query of ["%", " *", "_abc", "a", "token=abc", "https://x", "a\nb", "a".repeat(65)]) {
    expect(validLookup({ ...lookup, query })).toBe(false);
  }
  expect(validLookup({ ...lookup, action: "contacts.search" })).toBe(false);
  expect(validLookup({ ...lookup, query: "周报" })).toBe(true);
});

it("does not accept a raw capability on replicas and shows a translated recoverable error without backend details", async () => {
  const settings = { maxConcurrentSlots: 3, activeSlots: 1, personalMail: true };
  expect(localCapabilities(["personal.mail"], "other", settings)).not.toContain("personal.mail");
  expect(localCapabilities(["personal.mail"], "main", { ...settings, personalMail: false })).not.toContain("personal.mail");
  setLocale("zh-CN");
  await open();
  change("folder", "other");
  change("query", "周报");
  click("confirm");
  expect(await screen.findByTestId("fleet-personal-notice")).toHaveTextContent("无法核实");
  expect(id("notice")).not.toHaveTextContent("Unavailable");
  click("again");
  await choose();
  expect(id("query")).toHaveValue("");
  expect(id("folder")).toHaveValue("INBOX");
  expect(actions().filter((x) => x === "run")).toHaveLength(0);
});

async function offerMessage() {
  await open();
  expect(id("prepare")).not.toBeChecked();
  change("query", "River");
  click("prepare");
  expect(id("prepare")).toBeChecked();
  click("confirm");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("separate confirmation");
  await confirm();
  const selector = await screen.findByTestId("fleet-personal-message") as HTMLSelectElement;
  expect(selector).toHaveFocus();
  expect(id("read")).toBeDisabled();
  expect(screen.queryByTestId("fleet-personal-body")).toBeNull();
  expect(selector.options[1].text).toBe("River research notes");
  change("message", selector.options[1].value);
  expect(id("read")).toBeEnabled();
  click("read");
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const term of ["Local sample", "INBOX", "River research notes", "16 KiB", "0.1.61"]) {
    expect(message).toHaveTextContent(term);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(actions()).toEqual(["accounts", "review", "run"]);
  return selector.options[1].value;
}

it("requires a second decision for one cached message and clears the text on close", async () => {
  const messageRef = await offerMessage();
  await confirm();
  const body = await screen.findByTestId("fleet-personal-body");
  expect(body).toHaveTextContent("The team will meet at the river station.");
  expect(body.querySelector("a,img,iframe,object,script")).toBeNull();
  expect(id("again")).toHaveFocus();
  expect(screen.queryByTestId("fleet-personal-message")).toBeNull();
  expect(calls()[3]).toEqual({ type: "read", sourceReview: expect.any(String), confirmed: true, messageRef });
  expect(JSON.stringify(fleet.getState())).not.toContain("river station");
  click("close");
  expect(screen.queryByText(/river station/)).toBeNull();
  expect(actions().at(-1)).toBe("clear");
});

it("does not read bodies for cancelled or revoked confirmation and resets eligibility on folder changes", async () => {
  await offerMessage();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await screen.findByTestId("fleet-personal-notice")).toHaveTextContent("Message access cancelled");
  expect(actions()).not.toContain("read");
  click("again");
  await choose();
  expect(id("prepare")).not.toBeChecked();
  click("prepare");
  change("folder", "Sent");
  expect(id("prepare")).not.toBeChecked();
  change("action", "contacts.search");
  expect(screen.queryByTestId("fleet-personal-prepare")).toBeNull();
  change("action", "mail.search");
  expect(id("prepare")).not.toBeChecked();
  click("prepare");
  change("query", "River");
  click("confirm");
  await confirm();
  const next = await screen.findByTestId("fleet-personal-message") as HTMLSelectElement;
  change("message", next.options[1].value);
  click("read");
  await screen.findByTestId("confirm-dialog-message");
  act(() => vault.setState({ state: "locked", securityEpoch: 5 }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(screen.queryByTestId("fleet-personal-results")).toBeNull();
  expect(actions()).not.toContain("read");
});

it("rejects body offers unless explicitly requested and drops forged, expanded or unsafe body receipts", async () => {
  const binding = { context: crypto.randomUUID(), generation: "g" };
  const review: MailReview = { accountRef: crypto.randomUUID(), query: "River", folder: "INBOX", prepareBody: true,
    action: "mail.search", review: crypto.randomUUID(), version: "0.1.61", name: "Local", context: binding.context,
    expiresAtMs: Date.now() + 59000 };
  const choice = { subject: "The river", messageRef: crypto.randomUUID() };
  const results: MailResults = { review: review.review, action: review.action, expiresAtMs: review.expiresAtMs,
    context: binding.context, page: { items: [choice], limited: false } };
  expect(matchesResults(results, { ...review, prepareBody: false })).toBe(false);
  expect(matchesResults({ ...results, page: { items: [choice, { subject: choice.subject }], limited: true } }, review)).toBe(false);
  await expect(readLocalMessage(binding, review, results, "not-selected")).rejects.toThrow();
  expect(actions()).toEqual([]);
  const body = { ...choice, context: binding.context, sourceReview: review.review, expiresAtMs: review.expiresAtMs, text: "Ok" };
  for (const patch of [{ messageRef: crypto.randomUUID() }, { sourceReview: "other" }, { subject: "Other" }, { text: "a".repeat(16385) },
    { text: "文".repeat(5462) }, { text: "<img>" }, { text: "password=wrong" }, { text: "a\u202eb" },
    { text: "https://example.test" }, { html: "private" }, { attachments: [] }]) {
    invoke.mockResolvedValueOnce({ ...body, ...patch });
    await expect(readLocalMessage(binding, review, results, choice.messageRef)).rejects.toThrow();
  }
});

it("confirms only an explicit agenda horizon and separates its results from local mail", async () => {
  await open();
  change("query", "River");
  click("prepare");
  change("action", "calendar.list");
  for (const key of ["folder", "prepare", "query"]) expect(screen.queryByTestId("fleet-personal-" + key)).toBeNull();
  expect(id("range")).toHaveValue("1");
  change("range", "3");
  click("confirm");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  expect(dialog).toHaveTextContent("Next 72 hours");
  expect(dialog).toHaveTextContent("CalDAV cache");
  expect(dialog).not.toHaveTextContent("River");
  expect(dialog).not.toHaveTextContent("INBOX");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(calls()[1]).toEqual({ type: "reviewAgenda", accountRef: expect.any(String), days: 3 });
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  expect(await screen.findByTestId("fleet-personal-notice")).toHaveTextContent("cancelled");
  expect(actions()).not.toContain("run");
  click("again");
  await choose();
  expect(id("action")).toHaveValue("mail.search");
  change("action", "calendar.list");
  expect(id("range")).toHaveValue("1");
  change("range", "7");
  click("confirm");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("Next 168 hours");
  await confirm();
  const agenda = await screen.findByTestId("fleet-personal-agenda");
  expect(agenda).toHaveTextContent("Calendar last synced");
  expect(agenda).toHaveTextContent("Sample event");
  expect(agenda.querySelectorAll("time")).toHaveLength(1);
  expect(agenda).toHaveTextContent("omitted");
  expect(id("again")).toHaveFocus();
  expect(screen.queryByTestId("fleet-personal-results")).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("Sample event");
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-personal-agenda")).toBeNull();
  expect(actions().at(-1)).toBe("clear");
});

it("hides agenda access without a configured account and rejects calendar privilege injection", async () => {
  invoke.mockImplementation(async (name, args) => {
    const reply = await invokeOrchestration(name, args);
    if (name === endpoint && args.request.command.type === "accounts") {
      const list = reply as { accounts: { calendar: boolean }[] };
      list.accounts[0].calendar = false;
    }
    return reply;
  });
  await open();
  expect(screen.queryByRole("option", { name: "Upcoming calendar events" })).toBeNull();
  const binding = { generation: "g", context: crypto.randomUUID() };
  const account = { accountRef: crypto.randomUUID(), name: "Work", calendar: false };
  const accounts = { accounts: [account], context: binding.context, version: "0.1.61", expiresAtMs: Date.now() + 60000 };
  await expect(reviewAgenda(binding, accounts, account.accountRef, 3)).rejects.toThrow();
  expect(actions()).toEqual(["accounts"]);
});

it("rejects shifted windows, out-of-order events, extra details, stale sync state and wrong actions", async () => {
  const fromMs = Math.floor(Date.now() / 1000) * 1000;
  const range = { days: 1 as const, fromMs, untilMs: fromMs + 86400000 };
  const event = { title: "Start", startMs: fromMs + 1000 };
  const page: AgendaPage = { range, lastSyncMs: fromMs - 10000, limited: false, items: [event] };
  expect(matchesAgenda(page, range)).toBe(true);
  for (const patch of [
    { range: { ...range, fromMs: fromMs - 1 } }, { range: { ...range, untilMs: range.untilMs + 1000 } },
    { lastSyncMs: fromMs + 10000 }, { lastSyncMs: fromMs - 61 * 86400000 }, { items: Array(33).fill(event) },
    { items: [{ ...event, location: "private" }] }, { items: [{ ...event, startMs: range.untilMs }] },
    { items: [event, { ...event, startMs: fromMs }] }, { items: [{ ...event, title: "token=invalid" }] },
    { items: [{ ...event, title: "bad\u200btext" }] },
  ]) expect(matchesAgenda({ ...page, ...patch }, range)).toBe(false);
  const plan: AgendaReview = {
    context: crypto.randomUUID(), accountRef: crypto.randomUUID(), name: "Work", range,
    action: "calendar.list", version: "0.1.61", review: crypto.randomUUID(), expiresAtMs: fromMs + 30000,
  };
  invoke.mockResolvedValueOnce({ context: plan.context, review: plan.review, expiresAtMs: plan.expiresAtMs, page, action: "mail.search" });
  await expect(runAgenda({ generation: "g", context: plan.context }, plan)).rejects.toThrow();
});
