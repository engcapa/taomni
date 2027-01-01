import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { ComparisonCommand } from "../../../lib/orchestration/historyComparison";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const originalUrl = window.location.href;
const locale = getLocale();
const endpoint = "orchestration_history_search";
const ref = (n: number) => "10000000000040008000" + String(n).padStart(12, "0");
const run = (n: number) => "run-" + ref(n);
const item = (key: string) => screen.getByTestId("fleet-history-" + key);
const absent = (key: string) => expect(screen.queryByTestId("fleet-history-" + key)).toBeNull();
const click = (key: string) => fireEvent.click(item(key));
const query = (value = "payment") => fireEvent.change(item("query"), { target: { value } });
const add = (n: number) => {
  fireEvent.change(item("peer"), { target: { value: run(n) } });
  click("add");
};
const commands = (): ComparisonCommand[] => invoke.mock.calls
  .filter(([cmd, args]) => cmd === endpoint && args.request.command.type === "cross")
  .map(([, args]) => args.request.command);
const actions = () => commands().map((cmd) => cmd.action.type);
const confirm = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
const cancel = async () => fireEvent.click(await screen.findByTestId("confirm-dialog-cancel"));
const review = async () => {
  click("review-open");
  return screen.findByTestId("fleet-history-review");
};

beforeEach(() => {
  let serial = 0;
  vi.spyOn(crypto, "randomUUID").mockImplementation(() =>
    ("abf2ef93-ccf9-4f79-906f-" + String(++serial).padStart(12, "0")) as ReturnType<Crypto["randomUUID"]>);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", originalUrl);
});

async function open(mode = "ready") {
  window.history.replaceState({}, "", "/?fleetFixture=history-index&historyCompare=" + mode);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  absent("compare");
  fireEvent.click(screen.getByTestId("fleet-index-open"));
  await screen.findByTestId("fleet-history-compare");
  expect(actions()).toEqual([]);
}

function block(kind: string) {
  let done!: () => void;
  const gate = new Promise<void>((resolve) => { done = resolve; });
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const result = await invokeOrchestration(cmd, args);
    const request = args?.request as { command?: ComparisonCommand } | undefined;
    if (cmd === endpoint && request?.command?.action?.type === kind) await gate;
    return result;
  });
  return done;
}

it("adds and removes same-project peers individually and binds ordered grants to a single confirmed search", async () => {
  await open();
  fireEvent.change(screen.getByTestId("fleet-index-source"), { target: { value: "tasks" } });
  expect(item("compare")).toHaveTextContent("Task titles and states");
  expect(item("peer")).not.toHaveTextContent(run(5));
  expect(item("peer")).not.toHaveTextContent(run(6));
  expect(item("add")).toBeDisabled();
  query();
  expect(item("review-open")).toBeDisabled();
  add(3);
  add(2);
  add(4);
  expect(item("peer")).toBeDisabled();
  click("remove");
  expect(item("peer")).toBeEnabled();
  expect(await review()).toHaveTextContent("Revision 2");
  absent("results");
  click("approve");
  const question = await screen.findByTestId("confirm-dialog-message");
  const consent = question.textContent ?? "";
  expect(consent).toContain("payment");
  expect(consent).toContain("Task titles and states");
  expect(consent).toContain(run(1));
  expect(consent).toContain(run(2));
  expect(consent).toContain(run(3));
  expect(consent.indexOf(run(3))).toBeLessThan(consent.indexOf(run(2)));
  expect(consent).not.toContain(run(4));
  await cancel();
  await waitFor(() => expect(actions()).toEqual(["preview", "clear"]));
  absent("results");
  absent("review");
  await review();
  click("approve");
  await confirm();
  const results = await screen.findByTestId("fleet-history-results");
  expect(actions()).toEqual(["preview", "clear", "preview", "search", "check"]);
  const [, , preview, approved] = commands();
  expect(approved.context).toBe(preview.context);
  expect(approved.context).not.toBe(commands()[0].context);
  expect(approved.action).toMatchObject({ query: "payment", confirmed: true });
  expect(results).toHaveTextContent("task-" + ref(1));
  expect(results).toHaveTextContent("task-" + ref(2));
  expect(results).toHaveTextContent(run(3));
  expect(results).toHaveTextContent("No matching records");
  expect(results).not.toHaveTextContent("ledger");
  expect(results).not.toHaveTextContent("payment");
  expect(results).not.toHaveTextContent(run(4));
  expect(actions().filter((kind) => kind === "search")).toHaveLength(1);
  query("other");
  absent("results");
  absent("review");
  expect(actions().at(-1)).toBe("clear");
});

it("keeps validation local, guards IME and repeated Enter and returns focus after cancellation", async () => {
  await open();
  add(2);
  query("one two three four five six seven eight nine");
  expect(await screen.findByTestId("fleet-history-error")).toHaveTextContent("eight words");
  expect(item("query")).toHaveAttribute("aria-invalid", "true");
  query();
  fireEvent.compositionStart(item("query"));
  for (const key of ["Enter", "Escape"]) {
    expect(fireEvent.keyDown(item("query"), { key })).toBe(true);
    expect(item("query")).toHaveValue("payment");
  }
  fireEvent.compositionEnd(item("query"));
  fireEvent.keyDown(item("query"), { key: "Escape", keyCode: 229 });
  expect(item("query")).toHaveValue("payment");
  fireEvent.keyDown(item("query"), { key: "Enter", keyCode: 229 });
  fireEvent.keyDown(item("query"), { key: "Enter", repeat: true });
  expect(actions()).toEqual([]);
  expect(item("query")).toHaveValue("payment");
  item("query").focus();
  fireEvent.keyDown(item("query"), { key: "Enter" });
  await screen.findByTestId("fleet-history-review");
  expect(actions()).toEqual(["preview"]);
  click("approve");
  await cancel();
  await waitFor(() => expect(item("query")).toHaveFocus());
  fireEvent.keyDown(item("query"), { key: "Escape" });
  expect(item("query")).toHaveValue("");
  expect(item("review-open")).toBeDisabled();
  fireEvent.keyDown(item("query"), { key: "Escape" });
  expect(screen.queryByTestId("fleet-tools-modal")).toBeNull();
});

it("keeps limited coverage and first twenty matches visible for each source and retires on source change", async () => {
  await open();
  fireEvent.change(screen.getByTestId("fleet-index-source"), { target: { value: "events" } });
  add(2);
  query("task");
  expect(await review()).toHaveTextContent("Limit reached");
  expect(item("review")).toHaveTextContent("2 excluded");
  click("approve");
  await confirm();
  const panel = await screen.findByTestId("fleet-history-results");
  expect(panel.querySelectorAll("li")).toHaveLength(40);
  expect(panel).toHaveTextContent("first 20 matches");
  fireEvent.change(screen.getByTestId("fleet-index-source"), { target: { value: "objective" } });
  absent("results");
  expect(item("query")).toHaveValue("");
  expect(actions().at(-1)).toBe("clear");
});

it("requires fresh approval after an out-of-order reply and retains old single-run controls", async () => {
  await open("swapped");
  add(2);
  query();
  await review();
  click("approve");
  await confirm();
  expect(await screen.findByTestId("fleet-history-error")).toHaveTextContent("No retry was sent");
  absent("results");
  expect(actions()).toEqual(["preview", "search", "clear"]);
  expect(screen.getByTestId("fleet-index-build")).toBeEnabled();
  await review();
  click("approve");
  await confirm();
  await screen.findByTestId("fleet-history-results");
  expect(actions()).toEqual(["preview", "search", "clear", "preview", "search", "check"]);
});

it("refuses a missing peer index as a whole and explains how to reselect", async () => {
  await open("missing");
  query();
  add(2);
  add(4);
  click("review-open");
  expect(await screen.findByTestId("fleet-history-error")).toHaveTextContent("finish or rebuild");
  absent("results");
  absent("review");
  expect(actions()).toEqual(["preview", "clear"]);
  click("remove");
  await review();
  expect(item("approve")).toBeEnabled();
  click("clear");
  absent("review");
});

it("never exposes an unverified receipt and clears a pending read without replaying", async () => {
  await open();
  add(2);
  query();
  await review();
  const resolve = block("check");
  click("approve");
  await confirm();
  await waitFor(() => expect(actions().at(-1)).toBe("check"));
  absent("results");
  click("clear");
  await act(async () => resolve());
  expect(actions()).toEqual(["preview", "search", "check", "clear"]);
  absent("results");
  expect(item("query")).toHaveValue("");
});

it("withdraws the original dialog on a subscription swap and refuses late display on a Vault epoch change", async () => {
  await open();
  add(2);
  query();
  await review();
  click("approve");
  await screen.findByTestId("confirm-dialog-message");
  const subscriptionId = fleet.getState().subscriptionId;
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(actions()).toEqual(["preview", "clear"]);
  act(() => fleet.setState({ subscriptionId }));
  expect(screen.queryByTestId("fleet-history-compare")).toBeNull();
  expect(screen.queryByTestId("fleet-sources-toggle")).toBeNull();
  fireEvent.click(screen.getByTestId("fleet-index-open"));
  await screen.findByTestId("fleet-history-compare");
  add(2);
  query();
  await review();
  const resolve = block("search");
  click("approve");
  await confirm();
  await waitFor(() => expect(actions().at(-1)).toBe("search"));
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  await act(async () => resolve());
  absent("results");
  expect(actions().at(-1)).toBe("clear");
});

it("discards the group when one peer freezes and provides Chinese consent in the main window only", async () => {
  await open();
  act(() => setLocale("zh-CN"));
  add(2);
  query();
  expect(await review()).toHaveTextContent("修订");
  click("approve");
  expect(await screen.findByTestId("confirm-dialog-message")).toHaveTextContent("每次运行最多 20 条");
  await confirm();
  await screen.findByTestId("fleet-history-results");
  act(() => fleet.setState((s) => ({
    runs: s.runs.map((item) => item.id === run(2) ? { ...item, state: "frozen" as const } : item),
  })));
  absent("results");
  expect(actions().at(-1)).toBe("clear");
  act(() => fleet.setState({ windowLabel: "detached" }));
  absent("compare");
});
