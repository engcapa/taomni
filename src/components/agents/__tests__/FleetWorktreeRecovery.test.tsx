import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  dismissCheckout, reconcileCheckout, inspectCheckout, listCheckouts, type Review,
} from "../../../lib/orchestration/worktreeRecovery";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { archivedOwnerLosses, transientArchivedOwnerLoss } from "./archivedOwnerLoss";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const binding = { generation: "browser-stub-gen-1", runId: "run-billing-1" };
const url = window.location.href;
const locale = getLocale();
const endpoint = "orchestration_artifact_retirement";
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, args]) => args.request.command.operation);
const id = (key: string) => screen.getByTestId("fleet-checkout-" + key);
const query = (key: string) => screen.queryByTestId("fleet-checkout-" + key);
const click = async (key: string) => act(async () => { fireEvent.click(id(key)); });
const select = (index: number) => fireEvent.change(id("choice"), { target: {
  value: (id("choice") as HTMLSelectElement).options[index].value,
} });

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&artifacts=1&cleanup=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-checkout-open");
  await click("open");
  expect(id("cancel")).toHaveFocus();
}

it("keeps an observed absence distinct from a verified outcome and preserves quarantine", async () => {
  await open();
  expect(id("modal")).toHaveTextContent("Files, Git references");
  expect(id("inspect")).toBeDisabled();
  select(1);
  await click("inspect");
  expect(id("evidence")).toHaveTextContent("/disposable/trees/run-billing-1/d-01");
  expect(id("evidence")).toHaveTextContent("No successful removal was recorded");
  expect(id("apply")).toHaveTextContent("Record absence");
  expect(id("cancel")).toHaveFocus();
  expect(id("apply")).toBeDisabled();
  await click("confirm");
  await click("back");
  expect(commands().at(-1).type).toBe("dismiss");
  select(2);
  expect(id("quarantine")).toHaveTextContent("remains quarantined");
  await click("inspect");
  expect(id("evidence")).toHaveTextContent("Git reported successful removal");
  expect(id("apply")).toBeDisabled();
  expect(id("confirm")).not.toBeChecked();
  await click("confirm");
  await click("apply");
  expect(id("notice")).toHaveTextContent("Original removal receipt closed");
  const request = commands().at(-1);
  expect(request).toEqual({ type: "apply", decision: "closeReceipt", worktreeId: "wt-d-02",
    review: expect.any(String), confirmed: true });
  expect(JSON.stringify(commands())).not.toContain("disposable");
  await waitFor(() => expect(id("open")).toHaveFocus());
  act(() => setLocale("zh-CN"));
  await click("open");
  select(1);
  await click("inspect");
  expect(id("apply")).toHaveTextContent("登记缺失");
  await click("confirm");
  await click("apply");
  expect(id("notice")).toHaveTextContent("仍未确认移除");
});

it("does not inspect legacy entries or supply a usable decision for a changed repository", async () => {
  await open();
  select(3);
  expect(id("hold")).toHaveTextContent("Keep this checkout protected");
  expect(id("inspect")).toBeDisabled();
  select(4);
  expect(id("hold")).toHaveTextContent("already noted");
  expect(commands()).toEqual([{ type: "list", after: null }]);
  await click("next");
  expect(commands().at(-1)).toEqual({ type: "list", after: "wt-d-10" });
  select(1);
  await click("inspect");
  expect(id("hold")).toHaveTextContent("Keep this checkout protected");
  expect(query("evidence")).toBeNull();
  expect(query("apply")).toBeNull();
  await click("cancel");
  expect(query("modal")).toBeNull();
});

it("discards unconsumed decisions on Vault transition, capability loss or a changed run", async () => {
  await open();
  select(1);
  await click("inspect");
  const first = commands().length;
  act(() => vault.setState({ transitionPending: true }));
  await waitFor(() => expect(query("evidence")).toBeNull());
  expect(commands()[first].type).toBe("dismiss");
  act(() => vault.setState({ transitionPending: false, securityEpoch: 2 }));
  expect(fleet.getState().loading).toBe(true);
  expect(query("open")).toBeNull();
  await waitFor(() => expect(fleet.getState().loading).toBe(false));
  expect(id("open")).toBeEnabled();
  await click("open");
  select(2);
  await click("inspect");
  act(() => fleet.setState({ capabilities: [] }));
  expect(query("modal")).toBeNull();
  expect(commands().at(-1).type).toBe("dismiss");
  act(() => fleet.setState({ capabilities: ["worktree.recovery"] }));
  await click("open");
  select(1);
  await click("inspect");
  act(() => fleet.setState({ runs: [] }));
  expect(query("apply")).toBeNull();
  expect(commands().some((v) => v.type === "apply")).toBe(false);
});

it("shows uncertainty after a mismatched receipt and requires another review", async () => {
  await open();
  select(2);
  await click("inspect");
  await click("confirm");
  invoke.mockImplementationOnce(async (cmd, args) => ({
    ...await invokeOrchestration<object>(cmd, args), quarantined: false,
  }));
  await click("apply");
  expect(query("modal")).toBeNull();
  expect(id("notice")).toHaveTextContent("could not be confirmed");
  expect(commands().filter((v) => v.type === "apply")).toHaveLength(1);
  await click("open");
  expect(id("inspect")).toBeDisabled();
});

it("validates paths, receipt source, target identity, decision kind and immutable file status", async () => {
  const page = await listCheckouts(binding);
  const entry = page.items[0];
  const original = await inspectCheckout(binding, entry, page) as Review;
  for (const patch of [
    { repoRoot: "/private\u2060alias" }, { repoRoot: "/" + "界".repeat(1366) },
    { repoRoot: "../repo" }, { checkout: "/new/run/d-01" }, { checkout: "/x/../x/run-billing-1/d-01" },
    { branch: "refs/heads/main" }, { branch: "taomni/hidden.lock" }, { dispatchId: "different" },
    { verifiedAtMs: 1700000001000 }, { decision: "closeReceipt" }, { proof: "new" },
  ]) {
    invoke.mockResolvedValueOnce({ ...original, ...patch });
    await expect(inspectCheckout(binding, entry, page)).rejects.toThrow();
  }
  for (const patch of [{ worktreeId: "new" }, { filesChanged: true }, { review: crypto.randomUUID() },
    { decision: "closeReceipt" }, { status: "receiptClosed" }, { generation: "other" }]) {
    const fresh = await listCheckouts(binding);
    const approved = await inspectCheckout(binding, fresh.items[0], fresh) as Review;
    const { review, dispatchId, taskId, worktreeId, decision, quarantined } = approved;
    const result = { ...binding, review, dispatchId, taskId, worktreeId, decision, quarantined,
      filesChanged: false, status: "absenceRecorded" };
    const count = commands().length;
    invoke.mockResolvedValueOnce({ ...result, ...patch });
    await expect(reconcileCheckout(binding, approved)).rejects.toThrow();
    expect(commands()).toHaveLength(count + 1);
    expect(commands().at(-1).type).toBe("apply");
  }
  invoke.mockResolvedValueOnce({ ...binding, ...page, items: [entry, entry], more: false });
  await expect(listCheckouts(binding)).rejects.toThrow();
  await expect(reconcileCheckout(binding, { ...original, expiresAtMs: Date.now() - 1 })).rejects.toThrow();
});

it.each([{ ...binding, runId: "new-run" }, { ...binding, generation: "new-generation" }])(
  "keeps cursors, inspections and decisions in the original archived run when switching to %o", async (other) => {
    const page = await listCheckouts(binding);
    const entry = page.items[0];
    const review = await inspectCheckout(binding, entry, page) as Review;
    const count = commands().length;
    await expect(listCheckouts(other, page)).rejects.toThrow();
    await expect(inspectCheckout(other, entry, page)).rejects.toThrow();
    await expect(dismissCheckout(other, review)).rejects.toThrow();
    await expect(reconcileCheckout(other, review)).rejects.toThrow();
    expect(commands()).toHaveLength(count);
    await expect(reconcileCheckout(binding, review)).resolves.toBe("absenceRecorded");
  },
);

it("checks the selected row against the actual page before requesting a decision", async () => {
  const page = await listCheckouts(binding);
  const next = await listCheckouts(binding, page);
  const count = commands().length;
  await expect(inspectCheckout(binding, page.items[0], next)).rejects.toThrow();
  await expect(listCheckouts(binding, { ...page, items: page.items.slice(1) })).rejects.toThrow();
  expect(commands()).toHaveLength(count);
});

it("rejects future archives and all-zero Git object names, even with an otherwise valid review", async () => {
  const page = await listCheckouts(binding);
  const entry = page.items[0];
  const review = await inspectCheckout(binding, entry, page) as Review;
  invoke.mockResolvedValueOnce({ ...page, archivedAtMs: Date.now() + 300_000 });
  await expect(listCheckouts(binding)).rejects.toThrow();
  for (const length of [40, 64]) {
    const invalid = { ...review, head: "0".repeat(length) };
    invoke.mockResolvedValueOnce(invalid);
    await expect(inspectCheckout(binding, entry, page)).rejects.toThrow();
    const count = commands().length;
    await expect(reconcileCheckout(binding, invalid)).rejects.toThrow();
    expect(commands()).toHaveLength(count);
  }
});

it("closes the inventory on a future archive without showing a path or issuing a write", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&artifacts=1&cleanup=1&archiveFuture=1");
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  await screen.findByTestId("fleet-checkout-open");
  await click("open");
  expect(query("modal")).toBeNull();
  expect(id("notice")).toHaveTextContent("Reopen the inventory");
  expect(query("evidence")).toBeNull();
  expect(commands().map(({ type }) => type)).toEqual(["list"]);
});

it("withholds checkout paths when a delayed review cites a removal verified after inspection began", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&artifacts=1&cleanup=1&checkoutLateProof=1");
  await open();
  select(2);
  await click("inspect");
  expect(query("evidence")).toBeNull();
  expect(query("modal")).toBeNull();
  expect(query("apply")).toBeNull();
  expect(screen.queryByText("/disposable/source")).toBeNull();
  expect(id("notice")).toHaveTextContent("Reopen the inventory");
  await waitFor(() => expect(id("open")).toHaveFocus());
  expect(commands().map(({ type }) => type)).toEqual(["list", "inspect"]);
  await click("open");
  select(1);
  await click("inspect");
  expect(id("apply")).toHaveTextContent("Record absence");
  expect(id("confirm")).not.toBeChecked();
  await click("cancel");
  expect(commands().at(-1).type).toBe("dismiss");
  expect(commands().some((op) => op.type === "apply")).toBe(false);
});

it.each(["archive", "intent", "verified", "exact"])("checks the %s timestamp against the original inspection", async (part) => {
  const started = Date.now() - 5000;
  invoke.mockImplementationOnce(async (name, args) => ({
    ...await invokeOrchestration<object>(name, args), archivedAtMs: started + Number(part === "archive"),
  }));
  const page = await listCheckouts(binding);
  const row = page.items[part === "intent" ? 0 : 1];
  invoke.mockImplementationOnce(async (name, args) => ({
    ...await invokeOrchestration<object>(name, args), expiresAtMs: started + 60000,
    startedAtMs: started + Number(part === "intent"), verifiedAtMs: part === "intent" ? null : started + Number(part === "verified"),
  }));
  const result = inspectCheckout(binding, row, page);
  if (part !== "exact") {
    await expect(result).rejects.toThrow();
    expect(commands().some((op) => op.type === "apply")).toBe(false);
  } else {
    const review = await result as Review;
    await expect(reconcileCheckout(binding, review)).resolves.toBe("receiptClosed");
  }
});

it("retires the original page on continuation and refuses a copied inventory before IPC", async () => {
  const page = await listCheckouts(binding);
  const next = await listCheckouts(binding, page);
  const count = commands().length;
  await expect(inspectCheckout(binding, page.items[0], page)).rejects.toThrow();
  await expect(listCheckouts(binding, page)).rejects.toThrow();
  await expect(inspectCheckout(binding, next.items[0], { ...next })).rejects.toThrow();
  expect(commands()).toHaveLength(count);
  await expect(inspectCheckout(binding, next.items[0], next)).resolves.toBeNull();
});

it("ignores a late inspection after a new checkout has replaced its approval", async () => {
  const page = await listCheckouts(binding);
  let resume!: () => void;
  const waiting = new Promise<void>((resolve) => { resume = resolve; });
  invoke.mockImplementationOnce(async (name, args) => {
    const reply = await invokeOrchestration(name, args);
    await waiting;
    return reply;
  });
  const earlier = inspectCheckout(binding, page.items[0], page);
  const current = await inspectCheckout(binding, page.items[1], page) as Review;
  resume();
  await expect(earlier).rejects.toThrow();
  await expect(reconcileCheckout(binding, current)).resolves.toBe("receiptClosed");
  expect(commands().filter((op) => op.type === "apply")).toHaveLength(1);
});

it("requires the exact checkout ticket and retains one withdrawal after expiry", async () => {
  const page = await listCheckouts(binding);
  const review = await inspectCheckout(binding, page.items[0], page) as Review;
  const count = commands().length;
  await expect(dismissCheckout(binding, { ...review })).rejects.toThrow();
  await expect(reconcileCheckout(binding, { ...review })).rejects.toThrow();
  await expect(listCheckouts(binding, page)).rejects.toThrow();
  const clock = vi.spyOn(Date, "now").mockReturnValue(review.expiresAtMs);
  try {
    await expect(reconcileCheckout(binding, review)).rejects.toThrow();
    expect(commands()).toHaveLength(count);
    await dismissCheckout(binding, review);
    await expect(dismissCheckout(binding, review)).rejects.toThrow();
    expect(commands().filter((op) => op.type === "dismiss")).toHaveLength(1);
  } finally {
    clock.mockRestore();
  }
});

it("prevents replay of a checkout update after its response was lost", async () => {
  const page = await listCheckouts(binding);
  const review = await inspectCheckout(binding, page.items[0], page) as Review;
  invoke.mockRejectedValueOnce(new Error());
  await expect(reconcileCheckout(binding, review)).rejects.toThrow();
  await expect(reconcileCheckout(binding, review)).rejects.toThrow();
  await expect(dismissCheckout(binding, review)).rejects.toThrow();
  expect(commands().map((op) => op.type)).toEqual(["list", "inspect", "apply"]);
});

it("keeps an original epoch-zero archive and a 4096-byte repository location eligible", async () => {
  invoke.mockImplementationOnce(async (name, args) => ({ ...await invokeOrchestration<object>(name, args), archivedAtMs: 0 }));
  const page = await listCheckouts(binding);
  invoke.mockImplementationOnce(async (name, args) => ({
    ...await invokeOrchestration<object>(name, args), startedAtMs: 0, repoRoot: "/" + "界".repeat(1365),
  }));
  const review = await inspectCheckout(binding, page.items[0], page) as Review;
  expect(Object.isFrozen(page)).toBe(true);
  expect(Object.isFrozen(page.items)).toBe(true);
  expect(Object.isFrozen(page.items[0])).toBe(true);
  expect(Object.isFrozen(review)).toBe(true);
  await expect(reconcileCheckout(binding, review)).resolves.toBe("absenceRecorded");
});

it("invalidates the original checkout ticket even if the next inspection is protected", async () => {
  const page = await listCheckouts(binding);
  const review = await inspectCheckout(binding, page.items[0], page) as Review;
  await expect(inspectCheckout(binding, page.items[4], page)).resolves.toBeNull();
  const count = commands().length;
  await expect(reconcileCheckout(binding, review)).rejects.toThrow();
  await expect(dismissCheckout(binding, review)).rejects.toThrow();
  expect(commands()).toHaveLength(count);
  const replacement = await inspectCheckout(binding, page.items[1], page) as Review;
  await dismissCheckout(binding, replacement);
  await expect(listCheckouts(binding, page)).resolves.toMatchObject({ more: false });
});

it.each(archivedOwnerLosses)("worktree review drops private paths and consent after transient archived owner loss: %s", async (reason) => {
  await open();
  select(1);
  await click("inspect");
  await click("confirm");
  const apply = id("apply");
  await act(async () => { transientArchivedOwnerLoss(reason); apply.click(); });
  expect(query("modal")).toBeNull();
  expect(query("evidence")).toBeNull();
  expect(query("notice")).toBeNull();
  // A dismissed local review may release its ticket, never apply it.
  expect(commands().filter(({ type }) => type === "apply")).toHaveLength(0);
  await click("open");
  expect(id("inspect")).toBeDisabled();
  expect(query("evidence")).toBeNull();
});
