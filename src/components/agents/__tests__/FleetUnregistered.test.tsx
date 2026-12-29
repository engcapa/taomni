import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  dismissUnregistered, inspectUnregistered, recordUnregistered, verifyUnregistered, type Inspection, type Verification,
} from "../../../lib/orchestration/unregisteredCheckout";
import { dismissRegistration } from "../../../lib/orchestration/registration";
import { listCheckouts } from "../../../lib/orchestration/worktreeRecovery";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const binding = { generation: "browser-stub-gen-1", runId: "run-billing-1" };
const url = window.location.href;
const locale = getLocale();
const endpoint = "orchestration_artifact_retirement";
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, args]) => args.request.command.operation);
const actions = () => commands().filter((v) => v.type === "unregistered").map((v) => v.action);
const id = (key: string) => screen.getByTestId("fleet-unregistered-" + key);
const query = (key: string) => screen.queryByTestId("fleet-unregistered-" + key);
const click = async (key: string) => act(async () => { fireEvent.click(id(key)); });
const select = (index: number) => fireEvent.change(id("choice"), { target: {
  value: (id("choice") as HTMLSelectElement).options[index].value,
} });

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&registration=1&unregistered=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  vi.useRealTimers();
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-unregistered-open");
  await click("open");
  expect(id("cancel")).toHaveFocus();
}

async function prepare(index = 2) {
  select(index);
  await click("inspect");
  expect(id("cancel")).toHaveFocus();
  expect(id("confirm")).not.toBeChecked();
  expect(id("verify")).toBeDisabled();
  expect(query("record")).toBeNull();
}

async function verify(index = 2) {
  await prepare(index);
  await click("confirm");
  await click("verify");
  expect(id("cancel")).toHaveFocus();
}

async function later() {
  await click("next");
  expect(query("next")).toBeNull();
  expect(id("inspect")).toBeDisabled();
}

async function ready() {
  await open();
  await later();
  await verify();
  expect(id("record")).toBeDisabled();
  await click("confirm");
}

it("keeps one privacy-safe observation with independent file-read and preservation decisions", async () => {
  await open();
  for (const scope of ["registration", "checkout", "retained"]) expect(screen.getByTestId("fleet-" + scope + "-open")).toBeDisabled();
  select(6);
  await click("inspect");
  expect(id("block")).toHaveTextContent("No complete file and link baseline");
  expect(query("verify")).toBeNull();
  await later();
  await prepare();
  expect(id("evidence")).toHaveTextContent("T-152 · wt-d-12 · d-12");
  expect(id("evidence")).toHaveTextContent("2 files · 1536 bytes");
  expect(id("evidence")).toHaveTextContent("A Git lock was present at the baseline");
  expect(id("evidence")).toHaveTextContent("The current lock state is unknown");
  expect(id("evidence")).toHaveTextContent("registration folder is still present");
  expect(id("modal")).toHaveTextContent("128 entries, 12 levels and 16 MiB");
  expect(id("modal").textContent).not.toMatch(/\.git|\.txt|disposable|refs\/heads/);
  await click("confirm");
  await click("verify");
  expect(id("outcome")).toHaveTextContent("original files and attributes still match");
  expect(id("confirm")).not.toBeChecked();
  expect(id("record")).toBeDisabled();
  await click("confirm");
  await click("record");
  expect(id("receipt")).toHaveTextContent("T-152 · wt-d-12");
  expect(id("receipt")).toHaveTextContent("Cleanup and quarantine remain in place");
  await waitFor(() => expect(id("open")).toHaveFocus());
  const [, origin, verify, record] = actions();
  expect(origin).toEqual({ type: "inspect", worktreeId: "wt-d-12" });
  expect(verify).toEqual({ type: "verify", worktreeId: "wt-d-12", confirmed: true, review: expect.any(String) });
  expect(record).toEqual({ type: "record", worktreeId: "wt-d-12", confirmed: true, review: expect.any(String) });
  expect(verify.review).not.toBe(record.review);
  expect(JSON.stringify(commands())).not.toMatch(/guide|refs\/|taomni\/|\.git|\.txt|lockedAtBaseline|bytes|paths/);
  await click("open");
  await later();
  select(2);
  await click("inspect");
  await click("confirm");
  await click("verify");
  expect(id("evidence")).toHaveTextContent("Observation recorded on");
  expect(id("outcome")).toHaveTextContent("saved observation still matches");
  expect(query("record")).toBeNull();
  expect(query("confirm")).toBeNull();
  await click("cancel");
  expect(actions().filter((a) => a.type === "record")).toHaveLength(1);
});

it("keeps changed files, conflicting registrations and stale observations quarantined", async () => {
  await open();
  await later();
  await verify(3);
  expect(id("outcome")).toHaveTextContent("repository evidence changed");
  expect(query("confirm")).toBeNull();
  await click("back");
  select(4);
  await click("inspect");
  await click("confirm");
  await click("verify");
  expect(id("block")).toHaveTextContent("files or their attributes differ");
  expect(query("record")).toBeNull();
  select(5);
  await click("inspect");
  await click("confirm");
  await click("verify");
  expect(id("block")).toHaveTextContent("path or branch is already claimed");
  expect(query("confirm")).toBeNull();
  select(7);
  await click("inspect");
  expect(id("block")).toHaveTextContent("current validity is unknown");
  await click("cancel");
  expect(actions().some((row) => row.type === "record")).toBe(false);
});

it("reports only a missing parent at the original repository and restores keyboard focus on cancellation", async () => {
  await open();
  await later();
  await prepare(6);
  expect(id("evidence")).toHaveTextContent("No Git lock was observed at the baseline");
  expect(id("evidence")).toHaveTextContent("registration folder itself is missing");
  act(() => setLocale("zh-CN"));
  expect(id("evidence")).toHaveTextContent("当前锁状态未知");
  expect(id("evidence")).toHaveTextContent("原仓库内缺少整个登记父目录");
  await click("confirm");
  await click("verify");
  expect(id("outcome")).toHaveTextContent("其他位置可能仍保留登记");
  expect(id("confirm")).not.toBeChecked();
  await click("cancel");
  expect(actions().at(-1)).toEqual({ type: "dismiss", review: expect.any(String) });
  expect(actions().some((op) => op.type === "record")).toBe(false);
  await waitFor(() => expect(id("open")).toHaveFocus());
});

it("rejects a changed final receipt without replay and uses a fresh comparison after an uncertain reply", async () => {
  await ready();
  invoke.mockImplementationOnce(async (cmd, args) => ({
    ...await invokeOrchestration<object>(cmd, args), currentLockKnown: true,
  }));
  await click("record");
  expect(id("error")).toHaveTextContent("Could not confirm");
  expect(query("receipt")).toBeNull();
  await click("open");
  await later();
  await verify();
  expect(id("outcome")).toHaveTextContent("saved observation still matches");
  expect(query("record")).toBeNull();
  expect(actions().filter((op) => op.type === "record")).toHaveLength(1);
});

it("withdraws a review on capability change, subscription replacement and Vault transition", async () => {
  await ready();
  const capabilities = fleet.getState().capabilities;
  act(() => fleet.setState({ capabilities: capabilities.filter((v) => v !== "worktree.retained") }));
  expect(query("modal")).toBeNull();
  expect(query("open")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(screen.getByTestId("fleet-registration-open")).toBeEnabled();
  act(() => fleet.setState({ capabilities }));
  await click("open");
  await later();
  await verify();
  act(() => fleet.setState({ subscriptionId: "replacement" }));
  expect(query("modal")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  await click("open");
  await later();
  await prepare();
  act(() => vault.setState({ transitionPending: true }));
  expect(query("open")).toBeNull();
  expect(actions().at(-1).type).toBe("dismiss");
  expect(actions().some((op) => op.type === "record")).toBe(false);
});

it("cancels an in-flight read and discards its response when another checkout was selected", async () => {
  await open();
  await later();
  await prepare();
  await click("confirm");
  let resolve!: () => void;
  const wait = new Promise<void>((done) => { resolve = done; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    await wait;
    return invokeOrchestration(cmd, args);
  });
  await click("verify");
  expect(id("verify")).toBeDisabled();
  await click("cancel");
  const [, submitted, cancelled] = actions();
  expect(cancelled).toEqual({ type: "dismiss", review: submitted.review });
  await click("open");
  await later();
  await prepare(6);
  await act(async () => resolve());
  expect(id("evidence")).toHaveTextContent("wt-d-16");
  expect(query("outcome")).toBeNull();
  expect(query("record")).toBeNull();
});

it("expires the second approval at the original inspection deadline", async () => {
  await open();
  await later();
  vi.useFakeTimers();
  await verify();
  await click("confirm");
  act(() => { vi.advanceTimersByTime(60001); });
  expect(id("expired")).toBeVisible();
  expect(id("record")).toBeDisabled();
  expect(id("confirm")).not.toBeChecked();
  expect(actions().some((op) => op.type === "record")).toBe(false);
});

it("requires a separate capability and keeps the older owner reviews available without it", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&registration=1");
  resetOrchestrationStub();
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  expect(await screen.findByTestId("fleet-registration-open")).toBeEnabled();
  expect(screen.getByTestId("fleet-retained-open")).toBeEnabled();
  expect(query("open")).toBeNull();
});

async function read() {
  const first = await listCheckouts(binding);
  const next = await listCheckouts(binding, first);
  const item = next.items[1];
  const view = await inspectUnregistered(binding, item);
  if (view.status === "protected") throw new Error("expected an owner inspection");
  return { item, view };
}

it("strictly checks historical lock state, limits, receipt, target, scope and unexpected plaintext", async () => {
  const { item, view } = await read();
  for (const patch of [
    { checkout: "/private/blocked" }, { head: "b".repeat(40) }, { files: 129 }, { bytes: 16777217 },
    { limitEntries: 129 }, { currentLockKnown: true }, { quarantined: false }, { lockedAtBaseline: 1 },
    { retainedAtMs: null }, { previousAtMs: view.startedAtMs - 1 }, { expiresAtMs: Date.now() - 1 }, { worktreeId: "wt-other" },
  ]) {
    invoke.mockResolvedValueOnce({ ...view, ...patch });
    await expect(inspectUnregistered(binding, item)).rejects.toThrow();
  }
  await expect(dismissRegistration(binding, view.review)).rejects.toThrow();
  const proof = await verifyUnregistered(binding, view);
  if (proof.status !== "unregisteredReady" || !proof.review) throw new Error("expected a separate decision");
  for (const edit of [
    { review: view.review }, { previousAtMs: Date.now() }, { currentLockKnown: true }, { lockedAtBaseline: false },
    { directoryPresent: false }, { filesChanged: true }, { adminMissingHere: false }, { checkoutPresent: false },
    { files: 1 }, { bytes: 0 }, { inspection: crypto.randomUUID() }, { status: "registrationReady" },
  ]) {
    await expect(recordUnregistered(binding, view, { ...proof, ...edit } as Verification)).rejects.toThrow();
  }
  const injected = { ...view, branch: "private" } as Inspection;
  await expect(verifyUnregistered(binding, injected)).rejects.toThrow();
  await dismissUnregistered(binding, proof.review);
  await expect(recordUnregistered(binding, view, proof)).rejects.toThrow();
});

it("rejects fabricated baseline and mismatched protected responses without disclosing extra fields", async () => {
  const { item, view } = await read();
  for (const patch of [{ previousAtMs: 1 }, { reason: "unsafe" }, { path: "/tmp" }, { worktreeId: "wt-other" }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "protected", reason: "filesChanged",
      worktreeId: view.worktreeId, previousAtMs: null, ...patch });
    await expect(verifyUnregistered(binding, view)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(view);
  await expect(inspectUnregistered(binding, { ...item, state: "check" })).rejects.toThrow();
});

it("explains the prospective link evidence only in the original retained-file consent", async () => {
  await open();
  await click("cancel");
  const retained = (name: string) => screen.getByTestId("fleet-retained-" + name);
  const hit = async (name: string) => act(async () => { fireEvent.click(retained(name)); });
  await hit("open");
  fireEvent.change(retained("choice"), { target: { value: "wt-d-05" } });
  await hit("inspect");
  expect(screen.queryByTestId("fleet-retained-link-evidence")).toBeNull();
  await hit("confirm");
  await hit("compare");
  expect(retained("link-evidence")).toHaveTextContent("Git pointer and the registration folder");
  expect(id("open")).toBeDisabled();
  await hit("cancel");
  expect(commands().some((v) => v.action?.type === "keep")).toBe(false);
});
