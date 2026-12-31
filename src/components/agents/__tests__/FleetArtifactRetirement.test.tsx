import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  applyRetirement, inspectArtifact, listArtifacts, type ArtifactReview,
} from "../../../lib/orchestration/artifactRetirement";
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
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, args]) => args.request.command);
const id = (key: string) => screen.getByTestId("fleet-artifact-" + key);
const query = (key: string) => screen.queryByTestId("fleet-artifact-" + key);
const click = async (key: string) => act(async () => { fireEvent.click(id(key)); });
const select = (index: number) => fireEvent.change(id("choice"), { target: {
  value: (id("choice") as HTMLSelectElement).options[index].value,
} });

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&artifacts=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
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
  await screen.findByTestId("fleet-artifact-open");
  await click("open");
  expect(id("cancel")).toHaveFocus();
}

it("keeps old, missing and live references distinct across cancellation, fresh review and paging", async () => {
  await open();
  expect(id("modal")).toHaveTextContent("at least 30 days");
  expect(id("check")).toBeDisabled();
  select(1);
  expect(id("selection")).toHaveTextContent("uncommitted changes");
  await click("check");
  expect(id("target")).toHaveTextContent("refs/taomni/artifacts/T-141/d-01");
  expect(id("apply")).toHaveTextContent("Remove the reference");
  expect(id("apply")).toBeDisabled();
  await click("confirm");
  expect(id("apply")).toBeEnabled();
  await click("back");
  expect(commands().at(-1).type).toBe("dismiss");
  select(2);
  await click("check");
  expect(id("selection")).toHaveTextContent("earlier removal");
  expect(id("apply")).toHaveTextContent("Record absence");
  expect(id("confirm")).not.toBeChecked();
  expect(id("modal")).toHaveTextContent("No Git data will be deleted");
  await click("back");
  select(3);
  await click("check");
  expect(id("apply")).toHaveTextContent("Register the reference");
  act(() => setLocale("zh-CN"));
  expect(id("modal")).toHaveTextContent("本次保留该引用");
  await click("back");
  select(4);
  await click("check");
  expect(id("protected")).toHaveTextContent("仍在保留期");
  expect(query("confirm")).toBeNull();
  await click("next");
  expect(commands().at(-1)).toEqual({ type: "list", after: "wt-d-10" });
  expect(id("check")).toBeDisabled();
  expect(query("next")).toBeNull();
  select(1);
  await click("check");
  expect(id("protected")).toHaveTextContent("无法核实仓库");
  await click("cancel");
  expect(query("modal")).toBeNull();
  expect(commands().some((c) => c.type === "apply")).toBe(false);
});

it("submits one decision without any path or object override and rejects an unconfirmed outcome", async () => {
  await open();
  select(1);
  await click("check");
  await click("confirm");
  await act(async () => { fireEvent.click(id("apply")); fireEvent.click(id("apply")); });
  expect(commands().filter((r) => r.type === "apply")).toEqual([{
    type: "apply", worktreeId: "wt-d-01", decision: "remove", review: expect.any(String), confirmed: true,
  }]);
  expect(id("notice")).toHaveTextContent("No verified receipt");
  expect(query("target")).toBeNull();
  expect(query("modal")).toBeNull();
});

it("requires a valid current page and matching review before exposing any server-supplied path", async () => {
  const page = await listArtifacts(binding);
  const row = page.items[0];
  const review = await inspectArtifact(binding, row);
  for (const delta of [
    { extra: "private" }, { items: [{ ...row, raw: "unexpected" }, ...page.items.slice(1)] },
    { items: [row, row] }, { more: true, items: [] }, { runId: "other" }, { contentDays: 29 },
    { backupsChanged: true }, { items: [{ ...row, worktreeId: "wt-../other" }] },
  ]) {
    invoke.mockResolvedValueOnce({ ...page, ...delta });
    await expect(listArtifacts(binding)).rejects.toThrow();
  }
  expect(typeof review).toBe("object");
  const view = review as ArtifactReview;
  for (const delta of [
    { privateNote: "extra" }, { reference: "refs/heads/main" }, { reference: view.reference + "/nested" }, { treeOid: "0".repeat(40) },
    { worktreeId: "wt-other" }, { taskId: "other" }, { repoRoot: "relative/path" }, { repoRoot: "/root\nother" },
    { decision: "recordAbsence" }, { expiresAtMs: 1 }, { expiresAtMs: Date.now() + 1_000_000 },
    { pending: true }, { dirty: false }, { preservedAtMs: row.preservedAtMs + 1 }, { generation: "replaced" },
  ]) {
    invoke.mockResolvedValueOnce({ ...view, ...delta });
    await expect(inspectArtifact(binding, row)).rejects.toThrow();
  }
});

it("rejects cross-action receipts, expired reviews and a changed tree without claiming that Git removed it", async () => {
  const page = await listArtifacts(binding);
  for (const [index, status] of ["removed", "absenceRecorded", "registered"].entries()) {
    const view = await inspectArtifact(binding, page.items[index]) as ArtifactReview;
    const { reference, treeOid, worktreeId, review } = view;
    const receipt = { ...binding, status, reference, treeOid, worktreeId, review, backupsChanged: false, operationId: "10000000-0000-4000-8000-000000000001" };
    for (const delta of [
      { review: "other" }, { status: index === 0 ? "registered" : "removed" }, { operationId: "unknown" },
      { repoRoot: "/private" }, { treeOid: "b".repeat(40) }, { backupsChanged: true }, { reference: "other" }, { runId: "foreign" },
    ]) {
      invoke.mockResolvedValueOnce({ ...receipt, ...delta });
      await expect(applyRetirement(binding, view)).rejects.toThrow();
    }
    invoke.mockResolvedValueOnce(receipt);
    await expect(applyRetirement(binding, view)).resolves.toBe(status);
    const n = commands().length;
    await expect(applyRetirement({ ...binding, runId: "other" }, view)).rejects.toThrow();
    await expect(applyRetirement({ ...binding, generation: "other" }, view)).rejects.toThrow();
    await expect(applyRetirement(binding, { ...view, expiresAtMs: 1 })).rejects.toThrow();
    expect(commands()).toHaveLength(n);
  }
});

it("clears private targets on Vault transition and suppresses replies after switching owner windows", async () => {
  await open();
  select(1);
  await click("check");
  await click("confirm");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("modal")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 7 }));
  await click("open");
  expect(query("target")).toBeNull();
  select(1);
  let finish!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  fireEvent.click(id("check"));
  expect(id("check")).toBeDisabled();
  act(() => fleet.setState({ windowLabel: "detached" }));
  await act(async () => finish(null));
  expect(query("open")).toBeNull();
  expect(query("notice")).toBeNull();
  expect(commands().some((c) => c.type === "apply")).toBe(false);
});
