import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { ComparisonCommand } from "../../../lib/orchestration/historyComparison";
import type { SourceCommand } from "../../../lib/orchestration/historySourceGroup";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const href = window.location.href;
const locale = getLocale();
const endpoint = "orchestration_history_search";
const suffix = (n: number) => "10000000000040008000" + String(n).padStart(12, "0");
const run = (n: number) => "run-" + suffix(n);
const id = (name: string) => "fleet-sources-" + name;
const get = (name: string) => screen.getByTestId(id(name));
const find = (name: string) => screen.findByTestId(id(name));
const absent = (name: string) => expect(screen.queryByTestId(id(name))).toBeNull();
const click = (name: string) => fireEvent.click(get(name));
const change = (name: string, value: string) => fireEvent.change(get(name), { target: { value } });
const query = (value = "payment") => change("query", value);
const commands = (): (ComparisonCommand | SourceCommand)[] => invoke.mock.calls
  .filter(([cmd, args]) => cmd === endpoint && args.request.command.type === "cross")
  .map(([, args]) => args.request.command);
const actions = () => commands().map((cmd) => cmd.action.type);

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
  window.history.replaceState({}, "", href);
});

async function open(mode = "ready", legacy = false) {
  const parameter = legacy ? "historyCompare" : "historySources";
  window.history.replaceState({}, "", "/?fleetFixture=history-index&" + parameter + "=" + mode);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId("fleet-run-tools"));
  absent("toggle");
  fireEvent.click(screen.getByTestId("fleet-index-open"));
  await screen.findByTestId("fleet-history-compare");
  if (legacy) return;
  expect(get("toggle")).toHaveAttribute("aria-pressed", "false");
  click("toggle");
  expect(get("toggle")).toHaveAttribute("aria-pressed", "true");
  expect(screen.queryByTestId("fleet-history-compare")).toBeNull();
  expect(actions()).toEqual([]);
}

function add(n: number, source: string) {
  change("peer", run(n));
  change("source", source);
  click("add");
}

function block(kind: string) {
  let done!: () => void;
  const pending = new Promise<void>((resolve) => { done = resolve; });
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown>) => {
    const result = await invokeOrchestration(cmd, args);
    const request = args?.request as { command?: SourceCommand } | undefined;
    if (cmd === endpoint && request?.command?.action?.type === kind) await pending;
    return result;
  });
  return done;
}

async function preview() {
  click("review-open");
  return find("review");
}

async function question() {
  click("approve");
  return screen.findByTestId("confirm-dialog-message");
}

async function decide(yes = true) {
  fireEvent.click(await screen.findByTestId(yes ? "confirm-dialog-confirm" : "confirm-dialog-cancel"));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
}

async function allow(remaining?: string) {
  await question();
  await decide();
  if (remaining) await waitFor(() => expect(get("approve")).toHaveTextContent(remaining));
}

async function firstPeer() {
  add(2, "events");
  query();
  await preview();
  await allow("Event types");
  absent("results");
}

it("retains legacy comparison and single-run search without the new capability", async () => {
  await open("ready", true);
  absent("toggle");
  absent("panel");
  expect(screen.getByTestId("fleet-history-compare")).toBeInTheDocument();
  expect(screen.getByTestId("fleet-index-query")).toBeEnabled();
});

it("requires explicit different source and run choices before review and skips frozen or other projects", async () => {
  await open();
  expect(get("order")).toHaveTextContent(run(1));
  expect(get("peer")).not.toHaveTextContent(run(5));
  expect(get("peer")).not.toHaveTextContent(run(6));
  expect(get("source")).not.toHaveTextContent("Run objective");
  expect(get("remove")).toBeDisabled();
  change("peer", run(2));
  expect(get("add")).toBeDisabled();
  change("source", "tasks");
  query();
  expect(get("review-open")).toBeDisabled();
  click("add");
  expect(get("review-open")).toBeEnabled();
  expect(get("source")).not.toHaveTextContent("Task titles");
  expect(get("peer")).not.toHaveTextContent(run(2));
  change("source", "events");
  expect(get("review-open")).toBeDisabled();
  add(3, "events");
  add(4, "sessions");
  expect(get("peer")).toBeDisabled();
  expect(get("source")).toBeDisabled();
  click("remove");
  expect(get("source")).toBeEnabled();
  expect(get("order")).not.toHaveTextContent(run(4));
  expect(actions()).toEqual([]);
});

it("uses the shared keyboard picker above twelve options and keeps the other selection independent", async () => {
  await open("many");
  const peer = get("peer");
  expect(peer).toHaveAttribute("role", "combobox");
  fireEvent.keyDown(peer, { key: "End" });
  expect(peer).toHaveAttribute("aria-expanded", "true");
  fireEvent.keyDown(peer, { key: "Escape" });
  expect(peer).toHaveAttribute("aria-expanded", "false");
  fireEvent.keyDown(peer, { key: "End" });
  fireEvent.keyDown(peer, { key: "Enter" });
  expect(peer).toHaveTextContent(run(18));
  expect(get("add")).toBeDisabled();
  change("source", "tasks");
  click("add");
  expect(get("order")).toHaveTextContent(run(18));
  expect(actions()).toEqual([]);
});

it("presents one approval at a time and displays a total of 20 verified IDs including empty and limited groups", async () => {
  await open();
  add(2, "events");
  add(3, "tasks");
  add(4, "sessions");
  query();
  expect(await preview()).toHaveTextContent("Approved 0 of 4");
  expect(get("review")).toHaveTextContent("Limit reached");
  expect(get("review")).toHaveTextContent("2 excluded");
  for (let i = 0; i < 4; i++) {
    absent("results");
    const subject = await question();
    expect(subject).toHaveTextContent("Allow source " + (i + 1) + " of 4");
    expect(subject).toHaveTextContent("payment");
    expect(subject).toHaveTextContent(run(i + 1));
    expect(subject).toHaveTextContent("Only this source");
    expect(subject).toHaveTextContent("bcb56337-7523-439a-81bc-" + String([10, 22, 31, 43][i]).padStart(12, "0"));
    await decide();
    await waitFor(() => expect(get("review")).toHaveTextContent("Approved " + (i + 1) + " of 4"));
  }
  const results = await find("results");
  expect(results.querySelectorAll("li")).toHaveLength(20);
  expect(results).toHaveTextContent("20 record IDs");
  expect(results).toHaveTextContent("Event types · 18 matching records");
  expect(results).toHaveTextContent("more matches");
  expect(results).toHaveTextContent("No matching records");
  expect(results).toHaveTextContent("sess-disp-" + suffix(4));
  expect(results).not.toHaveTextContent("payment");
  expect(results).not.toHaveTextContent("ledger");
  expect(actions()).toEqual(["previewSources", ...Array(4).fill("approveSource"), "checkSources"]);
  const steps = commands().flatMap((cmd) => cmd.action.type === "approveSource" ? [cmd.action] : []);
  expect(steps.map((a) => a.target.run.runId)).toEqual([run(1), run(2), run(3), run(4)]);
  expect(new Set(steps.map((a) => a.challenge)).size).toBe(4);
  query("other");
  absent("review");
  absent("results");
  expect(actions().at(-1)).toBe("clear");
});

it("cancels after partial consent without leaking approval into the next query or same-source comparison", async () => {
  await open();
  await firstPeer();
  const context = commands()[0].context;
  await question();
  await decide(false);
  absent("review");
  absent("results");
  expect(actions()).toEqual(["previewSources", "approveSource", "clear"]);
  expect(await preview()).toHaveTextContent("Approved 0 of 2");
  expect(commands()[3].context).not.toBe(context);
  click("toggle");
  absent("panel");
  expect(actions().at(-1)).toBe("clear");
  expect(screen.getByTestId("fleet-history-query")).toHaveValue("");
  click("toggle");
  expect(get("query")).toHaveValue("");
  expect(get("order")).not.toHaveTextContent(run(2));
});

it("keeps local validation, IME and repeated Enter from approving and restores focus after Escape or Cancel", async () => {
  await open();
  add(2, "tasks");
  query("a b c d e f g h i");
  expect(await find("error")).toHaveTextContent("eight words");
  expect(get("query")).toHaveAttribute("aria-invalid", "true");
  query();
  fireEvent.compositionStart(get("query"));
  for (const key of ["Escape", "Enter"]) {
    expect(fireEvent.keyDown(get("query"), { key })).toBe(true);
    expect(get("query")).toHaveValue("payment");
  }
  fireEvent.compositionEnd(get("query"));
  for (const key of ["Enter", "Escape"]) fireEvent.keyDown(get("query"), { key, keyCode: 229 });
  fireEvent.keyDown(get("query"), { key: "Enter", repeat: true });
  expect(actions()).toEqual([]);
  get("query").focus();
  fireEvent.keyDown(get("query"), { key: "Enter" });
  await find("review");
  await question();
  await decide(false);
  await waitFor(() => expect(get("query")).toHaveFocus());
  fireEvent.keyDown(get("query"), { key: "Escape" });
  expect(get("query")).toHaveValue("");
  expect(get("review-open")).toBeDisabled();
  expect(screen.getByTestId("fleet-tools-modal")).toBeInTheDocument();
});

it("requires a new choice after a peer lacks independent authorization and leaves the original controls available", async () => {
  await open("missing");
  query();
  add(4, "tasks");
  click("review-open");
  expect(await find("error")).toHaveTextContent("build, finish or refresh");
  absent("review");
  absent("results");
  expect(screen.getByTestId("fleet-index-build")).toBeEnabled();
  click("remove");
  add(2, "events");
  await preview();
  click("clear");
  expect(get("query")).toHaveValue("");
  expect(actions()).toEqual(["previewSources", "clear", "previewSources", "clear"]);
});

it("cannot display anything until the full visibility check returns and cancellation consumes late results", async () => {
  await open();
  await firstPeer();
  const release = block("checkSources");
  await allow();
  await waitFor(() => expect(actions().at(-1)).toBe("checkSources"));
  absent("results");
  expect(get("panel")).toHaveAttribute("aria-busy", "true");
  click("clear");
  await act(async () => release());
  absent("results");
  expect(get("query")).toHaveValue("");
  expect(actions()).toEqual(["previewSources", "approveSource", "approveSource", "checkSources", "clear"]);
});

it("rejects reordered results and recovers only after both approvals are issued anew", async () => {
  await open("swapped");
  await firstPeer();
  await allow();
  expect(await find("error")).toHaveTextContent("No retry was sent");
  absent("results");
  expect(actions()).toEqual(["previewSources", "approveSource", "approveSource", "clear"]);
  await preview();
  await allow("Event types");
  await allow();
  expect(await find("results")).toHaveTextContent("20 record IDs");
  expect(commands()[4].context).not.toBe(commands()[0].context);
});

it("never retries or publishes a result if the verification receipt was lost", async () => {
  await open("lost");
  await firstPeer();
  await allow();
  expect(await find("error")).toHaveTextContent("No retry was sent");
  absent("results");
  expect(actions()).toEqual(["previewSources", "approveSource", "approveSource", "checkSources", "clear"]);
});

it("discards visible references on revocation without a second search", async () => {
  await open("revoked");
  await firstPeer();
  await allow();
  await find("results");
  await waitFor(() => expect(get("error")).toHaveTextContent("a source changed"), { timeout: 4000 });
  absent("results");
  expect(actions()).toEqual(["previewSources", "approveSource", "approveSource", "checkSources", "checkSources", "clear"]);
});

it("does not advance when the deadline expires inside the owner dialog", async () => {
  await open();
  await firstPeer();
  await question();
  vi.spyOn(Date, "now").mockReturnValue(Date.now() + 61_000);
  await decide();
  expect(await find("error")).toHaveTextContent("expired");
  expect(actions()).toEqual(["previewSources", "approveSource", "clear"]);
});

it("withdraws an open decision on owner replacement and hides late delivery after Vault rotation", async () => {
  await open();
  await firstPeer();
  await question();
  const subscriptionId = fleet.getState().subscriptionId;
  act(() => fleet.setState({ subscriptionId: "other" }));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(actions()).toEqual(["previewSources", "approveSource", "clear"]);
  act(() => fleet.setState({ subscriptionId }));
  expect(screen.queryByTestId("fleet-history-compare")).toBeNull();
  expect(screen.queryByTestId("fleet-sources-toggle")).toBeNull();
  fireEvent.click(screen.getByTestId("fleet-index-open"));
  await screen.findByTestId("fleet-history-compare");
  click("toggle");
  await firstPeer();
  const release = block("approveSource");
  await allow();
  await waitFor(() => expect(actions().at(-1)).toBe("approveSource"));
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  await act(async () => release());
  absent("results");
  expect(actions().at(-1)).toBe("clear");
});

it("withdraws the full group when one run changes and presents Chinese approval in the original window", async () => {
  await open();
  act(() => setLocale("zh-CN"));
  add(2, "tasks");
  query("trail 账册");
  expect(await preview()).toHaveTextContent("已批准 0 项");
  expect(await question()).toHaveTextContent("本次只批准这一项");
  await decide();
  await waitFor(() => expect(get("approve")).toHaveTextContent("任务标题"));
  await allow();
  expect(await find("results")).toHaveTextContent("合计显示 2 个记录编号");
  act(() => fleet.setState((s) => ({
    runs: s.runs.map((entry) => entry.id === run(2) ? { ...entry, state: "frozen" as const } : entry),
  })));
  absent("results");
  expect(actions().at(-1)).toBe("clear");
  act(() => fleet.setState({ windowLabel: "detached" }));
  absent("toggle");
  absent("panel");
});
