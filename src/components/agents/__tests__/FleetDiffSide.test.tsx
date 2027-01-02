import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationSubscriptionSnapshot, OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const locale = getLocale();
const id = (key: string) => screen.getByTestId("fleet-diff-" + key);
const row = (text: string) => within(screen.getByText(text).parentElement!);
const click = (key: string, shiftKey = false) => fireEvent.click(id(key), { shiftKey });
const edit = (text: string) => fireEvent.change(id("note-input"), { target: { value: text } });
const snapshotId = "ordinary-dual-side";
const path = "src/example-new.ts";

beforeEach(() => {
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => { cleanup(); setLocale(locale); });

async function open(durable = false, outdated = false) {
  const snap = await invokeOrchestration<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  snap.windowLabel = "main";
  snap.capabilities = durable ? ["plan-review", "diff-review", "diff.reanchor"] : [];
  const old = {
    id: "old-base-note", taskId: "T-141", snapshotId: "old-snapshot", filePath: "src/example-old.ts",
    startLine: 2, endLine: 2, body: "Earlier base note", status: "outdated" as const, revision: "1", side: "base",
    baseBlob: "a".repeat(40), reviewedBlob: "d".repeat(40), originalSnippet: "original base passage",
  };
  snap.annotations = outdated ? [old] : [];
  const review: NonNullable<OrchestrationTask["review"]> = {
    id: snapshotId, path, oldPath: "src/example-old.ts", baseBlob: "b".repeat(40), reviewedBlob: "c".repeat(40),
    lines: [
      { kind: "ctx", line: 1, baseLine: 10, text: "shared start" },
      { kind: "del", line: 2, baseLine: 11, text: "removed first" },
      { kind: "del", line: 2, baseLine: 12, text: "removed second" },
      { kind: "add", line: 2, text: "new content" },
      { kind: "ctx", line: 3, baseLine: 13, text: "shared tail" },
      { kind: "ctx", line: 4, baseLine: 15, text: "shared after gap" },
      { kind: "del", line: 5, text: "unknown old location" },
    ],
  };
  snap.tasks = snap.tasks.map((task) => task.id !== "T-141" ? task : { ...task, review });
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "orchestration_subscribe") return snap;
    if (durable && cmd === "orchestration_request" && args?.request?.command === "review.annotate") {
      const { id, taskId, snapshotId, startLine, endLine, body, side } = args.request.params;
      const returned = { id, taskId, snapshotId, filePath: path, startLine, endLine, body, side, status: "draft" as const };
      snap.annotations = [...(snap.annotations ?? []), returned];
      return { ok: true, requestId: args.request.requestId, result: { taskId } };
    }
    return invokeOrchestration(cmd, args);
  });
  render(<AgentsPlatformView />);
  await screen.findByText("removed first");
}

it("shows the captured base coordinates of deleted rows rather than their shared modified coordinate", async () => {
  await open();
  expect(row("removed first").getByRole("button")).toHaveTextContent("11");
  expect(row("removed second").getByRole("button")).toHaveTextContent("12");
  expect(row("unknown old location").queryByRole("button")).toBeNull();
  expect(screen.getAllByTestId("fleet-diff-line-2")).toHaveLength(1);
  click("line-2");
  expect(id("line-2")).toHaveAttribute("aria-pressed", "true");
  expect(row("removed first").getByRole("button")).toHaveAttribute("aria-pressed", "false");
  expect(row("removed second").getByRole("button")).toHaveAttribute("aria-pressed", "false");
});

it("preserves reversed base ranges and their side in a local ordinary annotation", async () => {
  await open();
  fireEvent.click(row("removed second").getByRole("button"));
  fireEvent.keyDown(row("removed first").getByRole("button"), { key: "Enter", shiftKey: true });
  expect(id("range")).toHaveTextContent("Base");
  expect(id("range")).toHaveTextContent("L11–L12");
  edit("Review removed lines");
  click("add-note");
  expect(id("annotation-draft")).toHaveTextContent("Base");
  expect(id("annotation-draft")).toHaveTextContent("L11–L12");
  expect(fleet.getState().annotations).toMatchObject([{
    snapshotId, filePath: path, side: "base", startLine: 11, endLine: 12, body: "Review removed lines", status: "draft",
  }]);
});

it("does not combine a base start with a modified end, or submit a range with uncaptured base lines", async () => {
  await open();
  click("base-line-10");
  click("line-3", true);
  expect(id("range")).toHaveTextContent("Modified");
  expect(id("range")).toHaveTextContent("L3–L3");
  expect(id("base-line-13")).toHaveAttribute("aria-pressed", "false");
  click("base-line-13");
  click("base-line-15", true);
  expect(id("range")).toHaveTextContent("L13–L15");
  edit("The range crosses an uncaptured line");
  expect(id("add-note")).toBeDisabled();
  expect(fleet.getState().annotations).toEqual([]);
  click("base-line-15");
  expect(id("range")).toHaveTextContent("L15–L15");
  expect(id("add-note")).toBeEnabled();
});

it("sends the ordinary base side and range through the existing annotation command and displays returned side", async () => {
  await open(true);
  click("base-line-10");
  click("base-line-12", true);
  edit("Base review passage");
  click("add-note");
  expect(await screen.findByTestId("fleet-diff-annotation-draft")).toHaveTextContent("Base");
  const request = invoke.mock.calls.find(([cmd, args]) => cmd === "orchestration_request" && args.request.command === "review.annotate");
  expect(request?.[1].request.params).toMatchObject({
    taskId: "T-141", snapshotId, side: "base", startLine: 10, endLine: 12, body: "Base review passage",
  });
  expect(id("annotation-draft")).toHaveTextContent("L10–L12");
});

it("reads an outdated base annotation on its original side without offering modified reanchor", async () => {
  await open(true, true);
  const card = id("annotation-outdated");
  expect(card).toHaveTextContent("Base · L2–L2");
  expect(id("reanchor-old")).toHaveTextContent("original base passage");
  expect(id("reanchor-current")).not.toHaveTextContent("new content");
  expect(card).toHaveTextContent("A comparison on the original side is unavailable");
  expect(card).toHaveTextContent("The snapshots or permissions do not support moving this note.");
  expect(screen.queryByTestId("fleet-diff-reanchor-open")).toBeNull();
});
