import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  applyRetirement, dismissArtifact, inspectArtifact, listArtifacts, type ArtifactReview,
} from "../../../lib/orchestration/artifactRetirement";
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
  const review = await inspectArtifact(binding, row, page);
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
    await expect(inspectArtifact(binding, row, page)).rejects.toThrow();
  }
});

it("rejects cross-action receipts, expired reviews and a changed tree without claiming that Git removed it", async () => {
  for (const [index, status] of ["removed", "absenceRecorded", "registered"].entries()) {
    const check = async (delta?: Record<string, unknown>) => {
      const page = await listArtifacts(binding);
      const item = page.items[index];
      const view = await inspectArtifact(binding, item, page) as ArtifactReview;
      const { reference, treeOid, worktreeId, review } = view;
      const n = commands().length;
      await expect(applyRetirement({ ...binding, runId: "other" }, view, page, item)).rejects.toThrow();
      await expect(applyRetirement({ ...binding, generation: "other" }, view, page, item)).rejects.toThrow();
      await expect(applyRetirement(binding, { ...view, expiresAtMs: 1 }, page, item)).rejects.toThrow();
      expect(commands()).toHaveLength(n);
      invoke.mockResolvedValueOnce({ ...binding, status, reference, treeOid, worktreeId, review, backupsChanged: false,
        operationId: "10000000-0000-4000-8000-000000000001", ...delta });
      const decision = applyRetirement(binding, view, page, item);
      if (delta) await expect(decision).rejects.toThrow();
      else await expect(decision).resolves.toBe(status);
      expect(commands().slice(n)).toEqual([{ type: "apply", worktreeId, decision: view.decision, review, confirmed: true }]);
    };
    for (const delta of [
      { review: "other" }, { status: index === 0 ? "registered" : "removed" }, { operationId: "unknown" },
      { repoRoot: "/private" }, { treeOid: "b".repeat(40) }, { backupsChanged: true }, { reference: "other" }, { runId: "foreign" },
      { worktreeId: "wt-other" }, { generation: "other" },
    ]) await check(delta);
    await check();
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

const day = 86_400_000;

it("refuses a future archive or an altered source page before asking for its successor", async () => {
  const page = await listArtifacts(binding);
  invoke.mockResolvedValueOnce({ ...page, archivedAtMs: Date.now() + day });
  await expect(listArtifacts(binding)).rejects.toThrow();
  const n = commands().length;
  for (const change of [
    { generation: "other" }, { runId: "other" }, { backupsChanged: true }, { more: "yes" },
    { status: "review" }, { items: page.items.slice(1) }, { contentDays: 31 },
    { items: [page.items[1], ...page.items.slice(1)] },
  ]) {
    await expect(listArtifacts(binding, { ...page, ...change } as typeof page)).rejects.toThrow();
  }
  expect(commands()).toHaveLength(n);
  const next = await listArtifacts(binding, page);
  expect(commands().at(-1)).toEqual({ type: "list", after: page.items.at(-1)?.worktreeId });
  expect(next.more).toBe(false);
});

it("never inspects a detached row, another run or a row remaining from the previous page", async () => {
  const page = await listArtifacts(binding);
  const row = page.items[0];
  const n = commands().length;
  await expect(inspectArtifact(binding, { ...row }, page)).rejects.toThrow();
  await expect(inspectArtifact({ ...binding, runId: "other" }, row, page)).rejects.toThrow();
  await expect(inspectArtifact({ ...binding, generation: "other" }, row, page)).rejects.toThrow();
  expect(commands()).toHaveLength(n);
  const next = await listArtifacts(binding, page);
  await expect(inspectArtifact(binding, row, next)).rejects.toThrow();
  await expect(inspectArtifact(binding, row, page)).rejects.toThrow();
  expect(commands()).toHaveLength(n + 1);
  await expect(inspectArtifact(binding, next.items[0], next)).resolves.toBe("unverified");
});

it.each(["archivedAtMs", "preservedAtMs"])("checks the %s retention boundary at issue time, even after a delayed reply", async (field) => {
  const initial = await listArtifacts(binding);
  const row = initial.items[0];
  const ticket = await inspectArtifact(binding, row, initial) as ArtifactReview;
  const issued = Date.now() - 2_000;
  const cutoff = issued - initial.contentDays * day;
  for (const late of [1, 0]) {
    const item = { ...row, preservedAtMs: field === "preservedAtMs" ? cutoff + late : cutoff - 100 };
    const archivedAtMs = field === "archivedAtMs" ? cutoff + late : cutoff - 100;
    invoke.mockResolvedValueOnce({ ...initial, archivedAtMs, items: [item], more: false });
    const page = await listArtifacts(binding);
    const offer = { ...ticket, ...item, expiresAtMs: issued + 60_000 };
    invoke.mockResolvedValueOnce(offer);
    const selected = inspectArtifact(binding, page.items[0], page);
    if (late) await expect(selected).rejects.toThrow();
    else await expect(selected).resolves.toEqual(offer);
    for (const status of ["protected", "unverified"]) {
      invoke.mockResolvedValueOnce({ ...binding, status, worktreeId: item.worktreeId });
      await expect(inspectArtifact(binding, page.items[0], page)).resolves.toBe(status);
    }
  }
});

it("rechecks the selected item, the exact page and the original reviewed tree before sending a decision", async () => {
  const page = await listArtifacts(binding);
  const item = page.items[0];
  const view = await inspectArtifact(binding, item, page) as ArtifactReview;
  const other = await listArtifacts(binding);
  const n = commands().length;
  await expect(applyRetirement(binding, view, other, other.items[0])).rejects.toThrow();
  await expect(applyRetirement(binding, view, page, page.items[1])).rejects.toThrow();
  await expect(applyRetirement(binding, { ...view, treeOid: "b".repeat(40) }, page, item)).rejects.toThrow();
  expect(commands()).toHaveLength(n);
  await expect(applyRetirement(binding, view, page, item)).rejects.toThrow();
  expect(commands().at(-1)?.type).toBe("apply");
  await expect(applyRetirement(binding, view, page, item)).rejects.toThrow();
  expect(commands()).toHaveLength(n + 1);
});

it("withdraws an expired preview only from its original run and never transfers it to a new page", async () => {
  const page = await listArtifacts(binding);
  const item = page.items[0];
  const view = await inspectArtifact(binding, item, page) as ArtifactReview;
  const clock = vi.spyOn(Date, "now").mockReturnValue(view.expiresAtMs);
  try {
    const n = commands().length;
    await expect(applyRetirement(binding, view, page, item)).rejects.toThrow();
    await expect(dismissArtifact({ ...binding, runId: "other" }, view, page)).rejects.toThrow();
    await expect(dismissArtifact({ ...binding, generation: "other" }, view, page)).rejects.toThrow();
    await expect(dismissArtifact(binding, view, { ...page })).rejects.toThrow();
    expect(commands()).toHaveLength(n);
    await dismissArtifact(binding, view, page);
    expect(commands().at(-1)).toEqual({ type: "dismiss", review: view.review });
    await expect(dismissArtifact(binding, view, page)).rejects.toThrow();
    expect(commands()).toHaveLength(n + 1);
  } finally {
    clock.mockRestore();
  }
});

it("does not display a private target or offer consent for a premature review and supports reopening", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&artifacts=1&artifactEarly=1");
  await open();
  select(1);
  await click("check");
  expect(query("target")).toBeNull();
  expect(query("confirm")).toBeNull();
  expect(query("modal")).toBeNull();
  expect(id("notice")).toHaveTextContent("Reopen the archive");
  expect(id("open")).toHaveFocus();
  expect(commands().map((cmd) => cmd.type)).toEqual(["list", "inspect"]);
  await click("open");
  expect(query("notice")).toBeNull();
  expect(id("check")).toBeDisabled();
  select(4);
  await click("check");
  expect(id("protected")).toHaveTextContent("still in use");
  await click("cancel");
  expect(commands().some((cmd) => cmd.type === "apply")).toBe(false);
});

it("discards a late preview after moving pages and rejects a superseded decision", async () => {
  const page = await listArtifacts(binding);
  const item = page.items[0];
  const first = await inspectArtifact(binding, item, page) as ArtifactReview;
  const newer = await inspectArtifact(binding, item, page) as ArtifactReview;
  const n = commands().length;
  await expect(applyRetirement(binding, first, page, item)).rejects.toThrow();
  await expect(dismissArtifact(binding, first, page)).rejects.toThrow();
  expect(commands()).toHaveLength(n);
  await dismissArtifact(binding, newer, page);
  let release!: () => void;
  invoke.mockImplementationOnce((cmd, args) => new Promise((resolve) => {
    release = () => resolve(invokeOrchestration(cmd, args));
  }));
  const delayed = inspectArtifact(binding, item, page);
  const next = await listArtifacts(binding, page);
  release();
  await expect(delayed).rejects.toThrow();
  expect(commands().filter((cmd) => cmd.type === "apply")).toHaveLength(0);
  await expect(inspectArtifact(binding, next.items[0], next)).resolves.toBe("unverified");
});

it("rejects substituted archive windows and cursors, but an empty final page remains valid", async () => {
  for (const change of [{ contentDays: 60 }, { archivedAtMs: 1000 }, { overlap: true }, {}]) {
    const page = await listArtifacts(binding);
    const { overlap, ...delta } = change;
    const data = { ...page, items: overlap ? [page.items[9]] : [], more: false, ...delta };
    invoke.mockResolvedValueOnce(data);
    const following = listArtifacts(binding, page);
    if (overlap || Object.keys(delta).length) await expect(following).rejects.toThrow();
    else await expect(following).resolves.toEqual(data);
  }
});

it("keeps a surviving reference eligible for conditional removal after an interrupted operation", async () => {
  const page = await listArtifacts(binding);
  const item = page.items[1];
  expect(item.pending).toBe(true);
  const absence = await inspectArtifact(binding, item, page) as ArtifactReview;
  await dismissArtifact(binding, absence, page);
  const result = { ...absence, review: crypto.randomUUID(), decision: "remove", treeOid: "d".repeat(64) };
  invoke.mockResolvedValueOnce(result);
  const live = await inspectArtifact(binding, item, page) as ArtifactReview;
  expect(live).toEqual(result);
  invoke.mockResolvedValueOnce({ ...binding, status: "removed", worktreeId: item.worktreeId,
    treeOid: live.treeOid, reference: live.reference, review: live.review, operationId: crypto.randomUUID(), backupsChanged: false });
  await expect(applyRetirement(binding, live, page, item)).resolves.toBe("removed");
});

it.each(archivedOwnerLosses)("artifact review retires private evidence and consent after transient archived owner loss: %s", async (reason) => {
  await open();
  select(1);
  await click("check");
  await click("confirm");
  const apply = id("apply");
  await act(async () => { transientArchivedOwnerLoss(reason); apply.click(); });
  expect(query("modal")).toBeNull();
  expect(query("target")).toBeNull();
  expect(query("notice")).toBeNull();
  expect(commands().map(({ type }) => type)).toEqual(["list", "inspect"]);
  await click("open");
  expect(query("target")).toBeNull();
  expect(id("check")).toBeDisabled();
});
