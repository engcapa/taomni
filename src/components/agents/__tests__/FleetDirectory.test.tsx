import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { checkedDirectoryListing, parseDirectory, safeDirectory, type DirectoryListing } from "../../../lib/orchestration/fileList";
import { planScope } from "../../../lib/orchestration/runPlan";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { directoryFixture } from "../../../stubs/commands/orchestrationSubscription";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const lang = getLocale();
const request = { runId: "run-billing-1", taskId: "T-141", dispatchId: "disp-141", path: "." };
const frame = () => directoryFixture(request, "test").result!;
const by = (id: string) => screen.getByTestId("fleet-directory-" + id);
const query = (id: string) => screen.queryByTestId("fleet-directory-" + id);
const calls = (name: string) => invoke.mock.calls
  .filter(([cmd, args]) => cmd === "orchestration_request" && args.request.command === name)
  .map(([, args]) => args.request);
const list = () => calls("domain.execute").filter((call) => call.params.action === "fs.list");
const click = async (id: string) => {
  fireEvent.click(by(id));
  await waitFor(() => expect(by("read")).toBeEnabled(), { timeout: 8000 });
};
const path = (value: string) => fireEvent.change(by("path"), { target: { value } });

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", "/?fleetFixture=run-tools&directory=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  setLocale(lang);
  window.history.replaceState({}, "", url);
});

async function open(tools = true) {
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  if (tools) {
    fireEvent.click(await screen.findByTestId("fleet-run-tools"));
    await screen.findByTestId("fleet-directory-read");
  }
}

it("reads one explicit page, binds later pages and keeps directory data outside the shared store", async () => {
  await open();
  expect(by("path")).toHaveValue(".");
  expect(list()).toHaveLength(0);
  expect(screen.getByTestId("fleet-file-stat-read")).toBeDisabled();
  await click("read");
  expect(list()[0].params).toEqual({ action: "fs.list", ...request });
  expect(by("summary")).toHaveTextContent("Page 1 · 32 items");
  expect(by("summary")).toHaveFocus();
  expect(by("rows").children).toHaveLength(32);
  expect(by("rows")).toHaveTextContent("docs");
  expect(by("rows")).toHaveTextContent("Folder");
  expect(by("rows")).not.toHaveTextContent("sample-31.md");
  expect(by("previous")).toBeDisabled();
  await click("next");
  expect(list()[1].params).toEqual({ action: "fs.list", ...request, offset: 32, review: frame().review });
  expect(list()[1].requestId).not.toEqual(list()[0].requestId);
  expect(by("summary")).toHaveTextContent("Page 2 · 2 items");
  expect(by("rows")).toHaveTextContent("sample-32.md");
  expect(by("next")).toBeDisabled();
  expect(JSON.stringify(fleet.getState())).not.toContain("sample-32.md");
  await click("previous");
  expect(list()[2].params).toEqual(list()[0].params);
  expect(by("summary")).toHaveTextContent("Page 1");
  await click("clear");
  expect(by("path")).toHaveFocus();
  expect(query("rows")).toBeNull();
  expect(list()).toHaveLength(3);
});

it("does not disclose hidden or malformed names, extra fields, swapped targets or inconsistent pagination", () => {
  const view = frame();
  expect(parseDirectory(view, request)).toEqual(view);
  const end = { ...view, offset: 32, nextOffset: null, entries: view.entries.slice(-2) };
  expect(parseDirectory(end, { ...request, offset: 32, review: view.review })).toEqual(end);
  expect(parseDirectory(end, { ...request, offset: 32, review: "d".repeat(64) })).toBeNull();
  for (const change of [
    { runId: "other" }, { taskId: "T-142" }, { dispatchId: "other" }, { path: "docs" }, { extra: 1 },
    { offset: 3 }, { review: "b" }, { action: "fs.stat" }, { nextOffset: 64 }, { entries: [] },
    { entries: [...view.entries].reverse() }, { entries: [...view.entries, view.entries[0]] },
  ]) expect(parseDirectory({ ...view, ...change }, request)).toBeNull();
  for (const name of ["../a", ".", ".git", " x", "x.", "doc/sub", "aa:b", "report\n", "a\u202b", "credentials.json", "secret.pem", "测".repeat(86)]) {
    expect(parseDirectory({ ...view, entries: [{ name, kind: "regular-file" }], nextOffset: null }, request)).toBeNull();
  }
  for (const entry of [{ kind: "directory", name: "new", body: "private" }, { name: "new", kind: "link" }]) {
    expect(parseDirectory({ ...view, nextOffset: null, entries: [entry] }, request)).toBeNull();
  }
  expect(parseDirectory({ ...view, nextOffset: null, entries: [view.entries[0], view.entries[0]] }, request)).toBeNull();
});

it("keeps IME and stale reads isolated across changes to the path, access and Vault", async () => {
  await open();
  for (const bad of ["", "..", "docs//a", "docs/.", "C:\\docs", "docs/.env", "credentials", "x".repeat(1025)]) {
    expect(safeDirectory(bad)).toBe(false);
    path(bad);
    expect(by("read")).toBeDisabled();
  }
  path("docs");
  fireEvent.compositionStart(by("path"));
  fireEvent.keyDown(by("path"), { key: "Enter" });
  fireEvent.compositionEnd(by("path"));
  fireEvent.keyDown(by("path"), { key: "Enter", keyCode: 229 });
  expect(list()).toHaveLength(0);
  fireEvent.keyDown(by("path"), { key: "Enter" });
  expect(await screen.findByTestId("fleet-directory-rows")).toHaveTextContent("report.md");
  path("empty");
  expect(query("rows")).toBeNull();
  await click("read");
  expect(by("summary")).toHaveTextContent("No eligible names");
  fireEvent.keyDown(by("path"), { key: "Escape" });
  expect(query("summary")).toBeNull();
  path(".");
  let release!: () => void;
  invoke.mockImplementationOnce((_: string, args: { request: { requestId: string } }) => new Promise((resolve) => {
    release = () => resolve(directoryFixture(request, args.request.requestId));
  }));
  fireEvent.click(by("read"));
  expect(by("read")).toBeDisabled();
  await click("clear");
  path("docs");
  await act(async () => { release(); });
  expect(query("rows")).toBeNull();
  await click("read");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("path")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 4 }));
  expect(by("path")).toHaveValue(".");
  expect(query("rows")).toBeNull();
  act(() => fleet.setState({ tasks: fleet.getState().tasks.map((item) => ({ ...item, requestedScope: ["worktree:read", "fs.stat"] })) }));
  expect(query("path")).toBeNull();
});

it("drops a stale second page, rejects a foreign request and recovers only with a fresh read", async () => {
  await open();
  await click("read");
  invoke.mockImplementationOnce((_: string, args) => {
    const reply = directoryFixture(args.request.params, args.request.requestId);
    return Promise.resolve({ ...reply, result: { ...reply.result, review: "b".repeat(64) } });
  });
  await click("next");
  expect(query("rows")).toBeNull();
  expect(by("error")).toHaveTextContent("Could not verify");
  expect(by("read")).toHaveFocus();
  invoke.mockResolvedValueOnce(directoryFixture(request, "other"));
  await click("read");
  expect(query("rows")).toBeNull();
  act(() => setLocale("zh-CN"));
  await click("read");
  expect(by("summary")).toHaveTextContent("第 1 页 · 本页 32 项");
  expect(by("rows")).toHaveTextContent("目录");
  fireEvent.click(screen.getByTestId("fleet-tools-close"));
  expect(query("rows")).toBeNull();
});

async function requestPlan() {
  await open(false);
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-modal");
  const field = (name: string) => screen.getByTestId("fleet-new-run-" + name);
  fireEvent.change(field("project"), { target: { value: "docs-project" } });
  fireEvent.change(field("objective"), { target: { value: "Read the public folder names" } });
  fireEvent.change(field("scope"), { target: { value: "read" } });
  const permission = screen.getByTestId("fleet-request-directory");
  expect(permission).not.toBeChecked();
  fireEvent.click(permission);
  expect(screen.getByTestId("fleet-plan-scope")).toHaveTextContent("fs.list");
  expect(screen.getByTestId("fleet-request-file-stat")).not.toBeChecked();
  fireEvent.click(field("submit"));
  const approve = await screen.findByTestId("fleet-approve-directory");
  expect(approve).not.toBeChecked();
  expect(calls("run.plan")[0].params.requestedScope).toEqual(["worktree:read", "fs.list"]);
  return approve;
}

it("does not inherit directory permission across a lock and allows the plan to proceed with a narrower scope", async () => {
  const approve = await requestPlan();
  fireEvent.click(approve);
  expect(approve).toBeChecked();
  act(() => vault.setState({ transitionPending: true }));
  expect(screen.queryByTestId("fleet-approve-directory")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 6 }));
  expect(screen.getByTestId("fleet-approve-directory")).not.toBeChecked();
  await act(async () => { fireEvent.click(screen.getByTestId("fleet-plan-approve")); });
  expect(calls("run.approve")[0].params.approvedScope).toEqual(["worktree:read"]);
  expect(screen.queryByTestId("fleet-approve-directory")).toBeNull();
});

it("accepts the complete personal receipt but refuses partial task counts and stale capabilities", async () => {
  const approve = await requestPlan();
  fireEvent.click(approve);
  const state = fleet.getState();
  const planned = state.tasks.find((item) => item.planOnly)!;
  const granted = ["worktree:read", "fs.list"];
  act(() => fleet.setState({ capabilities: state.capabilities.filter((id) => id !== "fs.list") }));
  expect(await fleet.getState().approvePlan(planned.runId, "approve", "docs-project", "main", granted)).toBe(false);
  expect(calls("run.approve")).toHaveLength(0);
  act(() => fleet.setState({ capabilities: state.capabilities }));
  const check = screen.getByTestId("fleet-approve-directory");
  expect(check).not.toBeChecked();
  fireEvent.click(check);
  invoke.mockResolvedValueOnce({ ok: true, result: {
    runId: planned.runId, decision: "approve", directoryApproved: true, affectedTasks: 2,
  } });
  await act(async () => { fireEvent.click(screen.getByTestId("fleet-plan-approve")); });
  expect(calls("run.approve")[0].params.approvedScope).toEqual(granted);
  expect(fleet.getState().error).toBe("orch.error.directoryReceiptMissing");
  expect(screen.getByTestId("fleet-plan-approve")).toBeDisabled();
  await act(async () => { await fleet.getState().refresh(); });
  expect(fleet.getState().error).toBeFalsy();
  await act(async () => {
    expect(await fleet.getState().approvePlan(planned.runId, "approve", "docs-project", "main", granted)).toBe(true);
  });
  expect(screen.queryByTestId("fleet-approve-directory")).toBeNull();
});

it("only requests the extension in a supporting main window and keeps exclusive plans separate", () => {
  const plan = { leadAgent: "Claude Code", projectId: "demo", baseRef: "main", objective: "Inspect", requestDirectory: true };
  const ctx = { capabilities: ["run.tools", "run.plan", "fs.list"], windowLabel: "main", acpV2Peer: null, ptyPresets: [] };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", "fs.list"]);
  expect(planScope({ ...plan, requestFileStat: true }, ctx)).toEqual(["worktree:read", "fs.stat", "fs.list"]);
  expect(planScope(plan, { ...ctx, windowLabel: "detached" })).toBeNull();
  expect(planScope(plan, { ...ctx, capabilities: ["run.plan", "run.tools"] })).toBeNull();
  expect(planScope({ ...plan, leadAgent: "Taomni Built-in" }, ctx)).toBeNull();
  expect(planScope({ ...plan, noteAction: "notes.read" }, ctx)).toBeNull();
});

function replacePage(patch: Record<string, unknown>) {
  invoke.mockImplementationOnce(async (_: string, { request: req }) => ({
    ok: true, requestId: req.requestId, seq: "10", result: { ...frame(), ...patch },
  }));
}

it.each(["sample-30.md", "sample-15.md"])("refuses a locally sorted continuation starting at %s", async (name) => {
  await open();
  await click("read");
  replacePage({ offset: 32, nextOffset: null, entries: [{ name, kind: "regular-file" }] });
  await click("next");
  expect(query("rows")).toBeNull();
  expect(query("summary")).toBeNull();
  expect(by("error")).toHaveTextContent("Could not verify");
  expect(by("read")).toHaveFocus();
  expect(list()).toHaveLength(2);
  await click("read");
  await click("next");
  expect(by("rows")).toHaveTextContent("sample-32.md");
  expect(list()[2].params).toEqual({ action: "fs.list", ...request });
});

it.each(["kind", "name", "continuation"])("rejects an altered %s on a returning page under the same review", async (field) => {
  await open();
  await click("read");
  await click("next");
  const change = field === "kind" ? { kind: "directory" } : { name: "sample-09a.md" };
  replacePage(field === "continuation" ? { nextOffset: null } : {
    entries: frame().entries.map((row, i) => i === 10 ? { ...row, ...change } : row),
  });
  await click("previous");
  expect(query("rows")).toBeNull();
  expect(by("error")).toHaveTextContent("Could not verify");
  expect(by("read")).toHaveFocus();
});

it("accepts a changed first page on explicit reread only with a new directory review", async () => {
  await open();
  await click("read");
  replacePage({ nextOffset: null, entries: [] });
  await click("read");
  expect(query("summary")).toBeNull();
  expect(by("error")).toHaveTextContent("Could not verify");
  await click("read");
  replacePage({ review: "b".repeat(64), nextOffset: null, entries: [] });
  await click("read");
  expect(by("summary")).toHaveTextContent("No eligible names");
  expect(query("error")).toBeNull();
});

it("checks UTF-8 order through three pages and rejects a changed non-adjacent terminal page", async () => {
  await open();
  const first = { entries: [...frame().entries.slice(0, 31), { name: "\ue000", kind: "directory" }] };
  const middle = {
    offset: 32, nextOffset: 64,
    entries: Array.from({ length: 32 }, (_, i) => ({ kind: "regular-file", name: "\u{10000}" + String(i).padStart(2, "0") })),
  };
  const end = { offset: 64, nextOffset: null, entries: [{ name: "\u{10001}", kind: "regular-file" }] };
  for (const [direction, patch, n] of [
    ["read", first, 1], ["next", middle, 2], ["next", end, 3],
    ["previous", middle, 2], ["previous", first, 1], ["next", middle, 2],
  ] as const) {
    replacePage(patch);
    await click(direction);
    expect(by("summary")).toHaveTextContent("Page " + n);
  }
  replacePage({ ...end, entries: [{ name: "\u{10002}", kind: "regular-file" }] });
  await click("next");
  expect(query("rows")).toBeNull();
  expect(by("error")).toHaveTextContent("Could not verify");
  expect(list()).toHaveLength(7);
  expect(JSON.stringify(fleet.getState())).not.toContain("\u{10000}");
});

it("retires a directory-only listing during a transient lock and discards its delayed page", async () => {
  await open();
  await click("read");
  let release!: () => void;
  invoke.mockImplementationOnce((_: string, { request: req }) => new Promise((resolve) => {
    release = () => resolve(directoryFixture(req.params, req.requestId));
  }));
  fireEvent.click(by("next"));
  expect(by("read")).toBeDisabled();
  act(() => {
    vault.setState({ transitionPending: true });
    vault.setState({ transitionPending: false });
  });
  await act(async () => { release(); });
  await waitFor(() => expect(by("read")).toBeEnabled());
  expect(query("rows")).toBeNull();
  expect(query("summary")).toBeNull();
  expect(list()).toHaveLength(2);
  await click("read");
  expect(by("summary")).toHaveTextContent("Page 1");
});

it("walks the 32 full pages in both directions without retaining old names or accepting a 33rd page", async () => {
  let listing: DirectoryListing | undefined;
  const review = frame().review;
  const offsets = Array.from({ length: 32 }, (_, i) => i * 32);
  for (const offset of [...offsets, ...offsets.slice(0, -1).reverse()]) {
    const entries = Array.from({ length: 32 }, (_, i) => ({
      name: "entry-" + String(offset + i).padStart(4, "0"), kind: "regular-file",
    }));
    const view = { ...frame(), entries, offset, nextOffset: offset === 992 ? null : offset + 32 };
    const target = offset ? { ...request, offset, review } : request;
    const parsed = parseDirectory(view, target)!;
    listing = await checkedDirectoryListing(listing, parsed, !!listing);
    expect(listing.page.offset).toBe(offset);
    if (offset === 992) {
      expect(parseDirectory({ ...view, nextOffset: 1024 }, target)).toBeNull();
      expect(parseDirectory({ ...view, offset: 1024 }, { ...target, offset: 1024 })).toBeNull();
    }
  }
  expect(listing?.seen.size).toBe(32);
  expect([...listing!.seen.values()].every((digest) => digest.byteLength === 32)).toBe(true);
  expect(JSON.stringify(listing!.page)).not.toContain("entry-1023");
});

it("checks the active view again after a delayed page digest and keeps a newly chosen directory", async () => {
  await open();
  await click("read");
  let release!: () => void;
  const digest = vi.spyOn(crypto.subtle, "digest").mockImplementationOnce(() => new Promise<ArrayBuffer>((resolve) => {
    release = () => resolve(new ArrayBuffer(32));
  }));
  fireEvent.click(by("next"));
  await waitFor(() => expect(digest).toHaveBeenCalledTimes(1));
  await click("clear");
  path("docs");
  await click("read");
  expect(by("rows")).toHaveTextContent("report.md");
  await act(async () => { release(); });
  expect(by("path")).toHaveValue("docs");
  expect(by("rows")).toHaveTextContent("report.md");
  expect(by("rows")).not.toHaveTextContent("sample-32.md");
  expect(list()).toHaveLength(3);
});
