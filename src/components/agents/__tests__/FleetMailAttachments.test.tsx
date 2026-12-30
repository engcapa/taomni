import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { signalPluginRegistryChanged } from "../../../lib/pluginRegistryEvents";
import type { MailCommand } from "../../../lib/orchestration/personalMail";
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
const id = (name: string) => screen.getByTestId("fleet-mail-part-" + name);
const click = (name: string) => fireEvent.click(id(name));
const absent = (name: string) => expect(screen.queryByTestId("fleet-mail-part-" + name)).toBeNull();
const find = (name: string) => screen.findByTestId("fleet-mail-part-" + name);
const calls = (): MailCommand[] => invoke.mock.calls.filter(([name]) => name === endpoint).map(([, args]) => args.request.command);
const requests = () => calls().flatMap((cmd) => cmd.type === "attachmentInfo" ? [cmd.request] : []);
const types = () => requests().map((r) => r.type);
const confirm = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
const cancel = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-cancel"));
const folder = (value: string) => fireEvent.change(id("folder"), { target: { value } });

beforeEach(() => {
  let serial = 0;
  vi.spyOn(crypto, "randomUUID").mockImplementation(() =>
    ("00ae1547-ab3c-49ec-a791-" + String(++serial).padStart(12, "0")) as ReturnType<Crypto["randomUUID"]>);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  setLocale(locale);
  window.history.replaceState({}, "", url);
  vault.setState(vault.getInitialState(), true);
});

async function open(mode = "sample", initial = "INBOX") {
  window.history.replaceState({}, "", "/?fleetFixture=personal-mail&attachmentInfo=" + mode);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  const opener = await screen.findByTestId("fleet-personal-open");
  opener.focus();
  fireEvent.click(opener);
  const account = await screen.findByTestId("fleet-personal-account") as HTMLSelectElement;
  absent("open");
  fireEvent.change(account, { target: { value: account.options[1].value } });
  fireEvent.change(screen.getByTestId("fleet-personal-folder"), { target: { value: initial } });
  fireEvent.change(screen.getByTestId("fleet-personal-query"), { target: { value: "old private query" } });
  fireEvent.click(screen.getByTestId("fleet-personal-prepare"));
  click("open");
  expect(await find("folder")).toHaveFocus();
  expect(id("panel")).not.toHaveTextContent("old private query");
  expect(id("panel")).toHaveTextContent("Local sample");
  for (const control of ["query", "text", "prepare", "draft", "confirm", "action", "account", "device"]) {
    expect(screen.queryByTestId("fleet-personal-" + control)).toBeNull();
  }
  expect(requests()).toHaveLength(0);
}

async function headers(mode = "sample") {
  await open(mode);
  click("review");
  const question = await screen.findByTestId("confirm-dialog-message");
  for (const label of ["Local sample", "Mail 0.1.61", "32 recent cached headers", "No body or attachment bytes"]) {
    expect(question).toHaveTextContent(label);
  }
  expect(types()).toEqual(["review"]);
  await confirm();
  await find("selection");
  if (mode !== "empty") expect(id("item-1")).toHaveFocus();
}

async function approval(mode = "sample") {
  await headers(mode);
  expect(id("review")).toBeDisabled();
  expect(id("selection")).toHaveTextContent("0 of 8");
  expect(id("panel")).not.toHaveTextContent("1240 bytes");
  click("item-2");
  click("item-1");
  expect(id("selection")).toHaveTextContent("2 of 8");
  click("review");
  const question = (await screen.findByTestId("confirm-dialog-message")).textContent ?? "";
  expect(question).toContain("Message 1 · 2026-04-01T10:00:00Z");
  expect(question).toContain("Message 3 · 2026-04-01T09:59:00Z");
  expect(question.indexOf("Message 1")).toBeLessThan(question.indexOf("Message 3"));
  expect(question).not.toContain("Message 4");
  expect(question).not.toContain("1240 bytes");
  expect(types()).toEqual(["review", "list"]);
}

it("binds two explicit owner decisions and displays only the chosen ordered metadata", async () => {
  await approval();
  await confirm();
  const results = await find("results");
  expect(results).toHaveTextContent("Attachment 1 · PDF · 1240 bytes");
  expect(results).toHaveTextContent("Attachment 2 · PNG · 68 bytes");
  expect(results).toHaveTextContent("Attachment 1 · TXT · 1241 bytes");
  expect(results).not.toHaveTextContent("1242 bytes");
  expect(results).toHaveTextContent("snapshot");
  expect(id("again")).toHaveFocus();
  expect(types()).toEqual(["review", "list", "inspect"]);
  expect(calls().some((c) => ["read", "run", "textSearch", "saveDraft"].includes(c.type))).toBe(false);
  for (const tag of ["img", "a", "iframe", "object", "embed"]) expect(results.querySelector(tag)).toBeNull();
  expect(JSON.stringify(fleet.getState())).not.toContain("1240 bytes");
  absent("item-1");
  click("again");
  expect(await screen.findByTestId("fleet-personal-account")).toHaveValue("");
  absent("results");
  fireEvent.click(screen.getByTestId("fleet-personal-close"));
  await waitFor(() => expect(screen.getByTestId("fleet-personal-open")).toHaveFocus());
});

it("does not reuse an earlier path or act on incomplete IME input, modified Enter or a declined header decision", async () => {
  await open("sample", "../mail");
  expect(id("folder")).toHaveValue("");
  expect(id("review")).toBeDisabled();
  folder("person@example.org");
  expect(id("folder")).toHaveAttribute("aria-invalid", "true");
  folder("项目/2026");
  fireEvent.compositionStart(id("folder"));
  fireEvent.keyDown(id("folder"), { key: "Enter" });
  fireEvent.compositionEnd(id("folder"));
  for (const args of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }, { ctrlKey: true }, { shiftKey: true }]) {
    fireEvent.keyDown(id("folder"), { key: "Enter", ...args });
  }
  expect(requests()).toHaveLength(0);
  fireEvent.keyDown(id("folder"), { key: "Enter" });
  await cancel();
  expect(await find("status")).toHaveTextContent("cancelled");
  expect(types()).toEqual(["review"]);
  absent("selection");
});

it("cannot use the first choice to inspect after declining or cancelling the second step", async () => {
  await approval();
  await cancel();
  expect(await find("status")).toHaveTextContent("cancelled");
  expect(types()).toEqual(["review", "list"]);
  absent("selection");
  absent("results");
  expect(id("again")).toHaveFocus();
});

it("distinguishes an empty verified inventory and offers a fresh account choice", async () => {
  await headers("empty");
  expect(id("empty")).toHaveTextContent("No eligible");
  expect(id("again")).toHaveFocus();
  absent("review");
  absent("results");
  expect(types()).toEqual(["review", "list"]);
});

it.each(["incomplete", "changed", "swapped", "lost"])("withdraws every row without retry on %s", async (mode) => {
  await approval(mode);
  await confirm();
  expect(await find("status")).toHaveTextContent("No retry");
  absent("results");
  absent("item-1");
  expect(types()).toEqual(["review", "list", "inspect"]);
  expect(id("again")).toHaveFocus();
});

it.each(["locked", "module", "hidden", "detached"])("retires an unconfirmed attachment selection on %s", async (cause) => {
  await approval();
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
  absent("selection");
  absent("results");
  expect(types()).toEqual(["review", "list"]);
});

it("drops an in-flight detail receipt after explicit cancellation", async () => {
  await approval();
  let release!: () => void;
  const delay = new Promise<void>((resolve) => { release = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    const output = await invokeOrchestration(cmd, args);
    await delay;
    return output;
  });
  await confirm();
  await waitFor(() => expect(types()).toContain("inspect"));
  expect(id("item-1")).toBeDisabled();
  click("cancel");
  await act(async () => release());
  expect(id("status")).toHaveTextContent("cancelled");
  absent("results");
  expect(types()).toEqual(["review", "list", "inspect"]);
});

it("shows Chinese timestamps and the original host version without expanding legacy access", async () => {
  await open("sample&deviceCalendar=1");
  act(() => setLocale("zh-CN"));
  expect(id("panel")).toHaveTextContent("Mail 0.1.62");
  click("review");
  await confirm();
  await find("selection");
  click("item-8");
  click("review");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("第 31 封");
  await confirm();
  expect(await find("results")).toHaveTextContent("附件 1 · TXT · 1247 字节");
});
