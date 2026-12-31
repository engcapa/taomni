import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetRetention } from "../FleetRetention";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const url = window.location.href;
const locale = getLocale();
const runId = "run-billing-1";
const generation = "browser-stub-gen-1";
const view = () => <FleetRetention runId={runId} generation={generation} />;
const id = (key: string) => screen.getByTestId("fleet-retention-" + key);
const absent = (key: string) => expect(screen.queryByTestId("fleet-retention-" + key)).toBeNull();
const token = "60dc69e2-5080-49cb-8e41-ec642c7a89ac";
const history = "3d76b67d-cb71-4889-9cdc-323694cd4b5a";
const row = { kind: "audit", id: "a".repeat(64) };
const tree = { id: "wt-disp-2", artifactRef: "refs/taomni/artifacts/T-142/disp-2" };
const policy = { auditDays: 90, usageDays: 92, contentDays: 30 };
const receipt = { runId, mode: "apply", expired: 1, more: false, digest: "b".repeat(64) };
const preview = () => ({
  runId, policy, previewId: token, expiresAtMs: Date.now() + 300000, items: [row],
  protectedWorktrees: [tree], unverifiedHistory: 0, protectedUsage: 2, protectedSnapshots: 0,
  backupsChanged: false, more: false, index: "transient",
});
const requests = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === "run.retention" ? [args.request] : []);
function response(result: unknown, crossed = false) {
  invoke.mockImplementationOnce(async (_cmd, { request }) =>
    ({ ok: true, requestId: crossed ? "crossed" : request.requestId, result }));
}
async function open() {
  render(view());
  await act(async () => { id("preview").click(); });
}
async function ready() {
  response(preview());
  await open();
  fireEvent.click(id("confirm"));
  expect(id("apply")).toBeEnabled();
}
let hidden = false;
function revoke(reason: string) {
  const { tasks, runs, selectedTaskId, subscriptionId } = fleet.getState();
  if (reason === "visibility") {
    hidden = true;
    document.dispatchEvent(new Event("visibilitychange"));
    hidden = false;
    document.dispatchEvent(new Event("visibilitychange"));
  }
  if (reason === "empty") { vault.setState({ state: "empty" }); vault.setState({ state: "unlocked" }); }
  if (reason === "pending") { vault.setState({ transitionPending: true }); vault.setState({ transitionPending: false }); }
  if (reason === "subscription") fleet.setState({ subscriptionId: null });
  if (reason === "window") fleet.setState({ windowLabel: "other" });
  if (reason === "selection") fleet.setState({ selectedTaskId: "T-142" });
  if (reason === "disconnected") fleet.setState({ connected: false });
  if (reason === "generation") fleet.setState({ generation: "other" });
  if (reason === "ambiguous") fleet.setState({ runs: [...runs, runs.find((r) => r.id === runId)!] });
  if (reason === "archive") fleet.setState({ runs: runs.map((r) => ({ ...r, state: "active" })) });
  if (reason === "replacement") fleet.setState({ runs: runs.map((r) => ({ ...r, createdAtMs: r.createdAtMs + 1 })) });
  if (reason === "revision") fleet.setState({ tasks: tasks.map((r) => ({ ...r, revision: "other" })) });
  fleet.setState({ tasks, runs, selectedTaskId, subscriptionId, generation, connected: true, windowLabel: "main" });
}

beforeEach(async () => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run");
  hidden = false;
  vi.spyOn(document, "hidden", "get").mockImplementation(() => hidden);
  setLocale("en");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
  await fleet.getState().refresh();
  fleet.setState({ selectedTaskId: "T-141" });
  expect(fleet.getState().runs.find((r) => r.id === runId)?.state).toBe("archived");
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

it.each(["visibility", "empty", "pending", "subscription", "window", "selection", "disconnected", "generation",
  "ambiguous", "archive", "replacement", "revision"])("never submits an earlier cleanup after %s loss", async (reason) => {
  await ready();
  const apply = id("apply");
  await act(async () => { revoke(reason); apply.click(); });
  absent("modal");
  absent("status");
  expect(requests()).toHaveLength(1);
});

it("keeps the same archived run and decision across an ordinary subscription replacement", async () => {
  await ready();
  act(() => fleet.setState({ subscriptionId: "fresh", runs: structuredClone(fleet.getState().runs) }));
  response(receipt);
  await act(async () => { id("apply").click(); });
  expect(id("status")).toHaveTextContent("Items removed");
  expect(requests()).toHaveLength(2);
});

it("never opens the data review for a missing Vault", () => {
  vault.setState({ state: "empty" });
  render(view());
  absent("preview");
});

it.each(["preview", "apply"])("discards an obsolete %s reply even if permission has already returned", async (step) => {
  if (step === "apply") await ready();
  else render(view());
  let finish!: () => void;
  invoke.mockImplementationOnce((_cmd, { request }) => new Promise((resolve) => {
    finish = () => resolve({ requestId: request.requestId, ok: true, result: step === "preview" ? preview() : receipt });
  }));
  fireEvent.click(id(step));
  await act(async () => { revoke("visibility"); finish(); });
  absent("modal");
  absent("status");
  expect(requests()).toHaveLength(step === "apply" ? 2 : 1);
});

it.each([
  { crossed: true }, { previewId: "arbitrary" }, { expiresAtMs: 8e15 }, { index: "on-disk" },
  { raw: "unsafe-value" }, { policy: { ...policy, raw: "unsafe-value" } },
  { items: [row, row] }, { items: [{ ...row, account: "unsafe-value" }] },
  { protectedWorktrees: [tree, tree] }, { protectedWorktrees: [{ ...tree, artifactRef: "/unsafe-value" }] },
  { protectedWorktrees: [{ ...tree, id: "wt-other" }] }, { protectedWorktrees: [{ ...tree, id: "../unsafe-value" }] },
  { protectedWorktrees: [{ ...tree, path: "unsafe-value" }] },
])("does not display a crossed or malformed cleanup projection %#", async (change) => {
  response("crossed" in change ? preview() : { ...preview(), ...change }, "crossed" in change);
  await open();
  absent("modal");
  expect(id("status")).toHaveTextContent("Review unavailable");
  expect(document.body).not.toHaveTextContent("unsafe-value");
});

it.each([{ crossed: true }, { expired: 0 }, { more: true }, { digest: "invalid" }, { historyIntent: history },
  { raw: "unsafe-value" }, { runId: "other" }])("requires a new preview on an unconfirmed cleanup receipt %#", async (change) => {
  await ready();
  response("crossed" in change ? receipt : { ...receipt, ...change }, "crossed" in change);
  await act(async () => { id("apply").click(); });
  absent("modal");
  expect(id("status")).toHaveTextContent("could not be confirmed");
  expect(requests()).toHaveLength(2);
});

it("checks the exact policy and keeps policy changes separate from deletion", async () => {
  await ready();
  fireEvent.change(id("mode"), { target: { value: "annual" } });
  expect(id("apply")).toBeDisabled();
  fireEvent.click(id("confirm"));
  response({ runId, mode: "policy", expired: 0, policy: { auditDays: 365, usageDays: 365, contentDays: 365 } });
  await act(async () => { id("apply").click(); });
  expect(id("status")).toHaveTextContent("Retention policy saved");
  expect(requests()[1].params).toMatchObject({ mode: "policy", previewId: token, confirm: true });
});

it.each([true, false])("binds one history receipt to the reviewed deadline (%s)", async (exact) => {
  const page = { ...preview(), items: [{ ...row, kind: "history" }] };
  response(page);
  await open();
  fireEvent.click(id("confirm"));
  response({ ...receipt, historyIntent: history, executeBefore: page.expiresAtMs + (exact ? 0 : 1), historyAfter: "" });
  await act(async () => { id("apply").click(); });
  expect(id("status")).toHaveTextContent(exact ? "Items removed" : "could not be confirmed");
});
