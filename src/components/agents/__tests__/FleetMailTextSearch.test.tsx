import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { signalPluginRegistryChanged } from "../../../lib/pluginRegistryEvents";
import { localAccounts, type MailCommand } from "../../../lib/orchestration/personalMail";
import { findText, listText, reviewText, textFolder, textQuery } from "../../../lib/orchestration/personalTextSearch";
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
const id = (name: string) => screen.getByTestId("fleet-text-mail-" + name);
const click = (name: string) => fireEvent.click(id(name));
const absent = (name: string) => expect(screen.queryByTestId("fleet-text-mail-" + name)).toBeNull();
const find = (name: string) => screen.findByTestId("fleet-text-mail-" + name);
const change = (name: string, value: string) => fireEvent.change(id(name), { target: { value } });
const calls = (): MailCommand[] => invoke.mock.calls.filter(([name]) => name === endpoint).map(([, args]) => args.request.command);
const requests = () => calls().flatMap((cmd) => cmd.type === "textSearch" ? [cmd.request] : []);
const confirm = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=personal-mail&textSearch=sample");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  setLocale(locale);
  window.history.replaceState({}, "", url);
  vault.setState(vault.getInitialState(), true);
});

async function open(folder = "INBOX") {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  const opener = await screen.findByTestId("fleet-personal-open");
  opener.focus();
  fireEvent.click(opener);
  const account = await screen.findByTestId("fleet-personal-account") as HTMLSelectElement;
  expect(screen.queryByTestId("fleet-personal-text")).toBeNull();
  fireEvent.change(account, { target: { value: account.options[1].value } });
  fireEvent.change(screen.getByTestId("fleet-personal-folder"), { target: { value: folder } });
  fireEvent.change(screen.getByTestId("fleet-personal-query"), { target: { value: "old title" } });
  fireEvent.click(screen.getByTestId("fleet-personal-text"));
  expect(await find("folder")).toHaveValue(folder);
  expect(id("modal")).not.toHaveTextContent("old title");
  expect(id("account")).toHaveTextContent("Local sample");
  expect(requests()).toHaveLength(0);
}

async function inspect() {
  await open();
  click("review");
  const first = await screen.findByTestId("confirm-dialog-message");
  expect(first).toHaveTextContent("INBOX");
  expect(first).toHaveTextContent("No message body");
  expect(requests().map((r) => r.type)).toEqual(["review"]);
  await confirm();
  await find("query");
  expect(id("query")).toHaveFocus();
  expect(id("limited")).toHaveTextContent("omitted");
  expect(id("item-1")).toBeDisabled();
  expect(id("review")).toBeDisabled();
}

async function approve() {
  await inspect();
  change("query", "bridge");
  click("item-2");
  click("item-1");
  click("review");
  const question = await screen.findByTestId("confirm-dialog-message");
  for (const phrase of ["bridge", "INBOX", "Mail 0.1.61", "1. May planning", "2. Workshop time", "twice"]) {
    expect(question).toHaveTextContent(phrase);
  }
  expect(question).not.toHaveTextContent("Revised agenda");
  expect(question).not.toHaveTextContent("west bridge");
  expect(requests().map((r) => r.type)).toEqual(["review","list"]);
}

it("confirms each boundary and releases one boolean result per selected subject without body text", async () => {
  await approve();
  await confirm();
  const results = await find("results");
  expect(results).toHaveTextContent("1 of 2");
  expect(results).toHaveTextContent("Match · May planning");
  expect(results).toHaveTextContent("No match · Workshop time");
  for (const value of ["Revised agenda", "bridge", "Bring the tools"]) {
    expect(results).not.toHaveTextContent(value);
    expect(JSON.stringify(fleet.getState())).not.toContain(value);
  }
  expect(id("again")).toHaveFocus();
  expect(requests().map((r) => r.type)).toEqual(["review","list","find"]);
  expect(calls().some((cmd) => cmd.type === "read" || cmd.type === "run")).toBe(false);
  absent("query");
  absent("item-1");
  click("close");
  await waitFor(() => expect(screen.getByTestId("fleet-personal-open")).toHaveFocus());
});

it("does not send a folder on invalid input, IME or a modified shortcut and retires an unsigned decision", async () => {
  await open("Archive/2026");
  change("folder", "../mail");
  expect(id("review")).toBeDisabled();
  change("folder", "INBOX");
  for (const args of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }, { ctrlKey: true }]) {
    fireEvent.keyDown(id("folder"), { key: "Enter", ...args });
  }
  expect(requests()).toHaveLength(0);
  fireEvent.keyDown(id("folder"), { key: "Enter" });
  fireEvent.click(await screen.findByTestId("confirm-dialog-cancel"));
  expect(await find("status")).toHaveTextContent("cancelled");
  expect(requests().map((req) => req.type)).toEqual(["review"]);
  absent("item-1");
});

it("clears previous consent when the literal changes and never submits a cancelled body read", async () => {
  await inspect();
  change("query", "x");
  expect(id("invalid")).toHaveTextContent("2 to 64");
  change("query", "bridge");
  click("item-1");
  expect(id("review")).toBeEnabled();
  change("query", "Bridge");
  expect(id("item-1")).not.toBeChecked();
  expect(id("review")).toBeDisabled();
  click("item-3");
  fireEvent.keyDown(id("query"), { key: "Enter" });
  fireEvent.click(await screen.findByTestId("confirm-dialog-cancel"));
  expect(await find("status")).toHaveTextContent("cancelled");
  absent("item-3");
  expect(requests().map((req) => req.type)).toEqual(["review","list"]);
});

it("discards the whole reply when the last item is missing", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=personal-mail&textSearch=incomplete");
  await approve();
  await confirm();
  expect(await find("status")).toHaveTextContent("could not be verified");
  absent("results");
  absent("query");
  absent("item-1");
  expect(requests().filter((r) => r.type === "find")).toHaveLength(1);
});

it.each(["locked", "module", "hidden", "detached"])("withdraws an unsubmitted text decision on %s", async (cause) => {
  await approve();
  await act(async () => {
    if (cause === "locked") vault.setState({ state: "locked", securityEpoch: 9 });
    else if (cause === "module") signalPluginRegistryChanged("mail");
    else if (cause === "detached") fleet.setState({ windowLabel: "other" });
    else {
      const hide = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
      try { document.dispatchEvent(new Event("visibilitychange")); } finally { hide.mockRestore(); }
    }
  });
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  absent("query");
  absent("item-1");
  expect(requests().some((r) => r.type === "find")).toBe(false);
});

it("validates the lower and upper bounds of an exact query", () => {
  for (const raw of ["","x","password=private","a\nb","a\u202eb","https://example.test","a".repeat(65)]) {
    expect(textQuery(raw)).toBe(false);
  }
  for (const raw of ["桥梁","🌍".repeat(64),"literal.*?"]) expect(textQuery(raw)).toBe(true);
  for (const raw of ["","a/../b","*","a//b","vault:secret"]) expect(textFolder(raw)).toBe(false);
});

it("binds the original account, candidate order, clock, request and exact reply shape", async () => {
  const binding = { generation: "browser-stub-gen-1", context: crypto.randomUUID() };
  const accounts = await localAccounts(binding);
  const source = { binding, accounts, account: accounts.accounts[0] };
  const offer = await reviewText(source, "INBOX");
  const list = await listText(source, offer);
  const rows = list.page.items;
  const run = () => findText(source, offer, list, "bridge", rows);
  for (const selected of [[], [rows[0],rows[0]], [rows[1],rows[0]], [{ ...rows[0], subject: "other" }]]) {
    await expect(findText(source,offer,list,"bridge",selected)).rejects.toThrow();
  }
  await expect(findText({ ...source, account: { ...source.account, accountRef: crypto.randomUUID() } },
    offer,list,"bridge",rows)).rejects.toThrow();
  expect(requests()).toHaveLength(2);
  for (const fault of ["context","review","request","expiration","order","extra","missing","string"]) {
    invoke.mockImplementationOnce(async (_,args) => {
      const response = { context: binding.context, sourceReview: offer.review,
        requestId: args.request.command.request.decision.requestId, expiresAtMs: offer.expiresAtMs,
        matches: rows.map((item) => ({ messageRef: item.messageRef, matched: true })) };
      if (fault === "context") response.context = crypto.randomUUID();
      if (fault === "review") response.sourceReview = crypto.randomUUID();
      if (fault === "request") response.requestId = crypto.randomUUID();
      if (fault === "expiration") response.expiresAtMs--;
      if (fault === "order") response.matches.reverse();
      if (fault === "extra") Object.assign(response.matches[0], { text: "extra field" });
      if (fault === "missing") response.matches.pop();
      if (fault === "string") Object.assign(response.matches[0], { matched: "yes" });
      return response;
    });
    await expect(run()).rejects.toThrow();
  }
});
