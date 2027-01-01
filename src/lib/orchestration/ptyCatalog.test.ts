import { expect, it } from "vitest";
import { catalogPins, readCatalog } from "./agentCatalog";
import { matchesDecision, readPtyPresets, validFrame, validPrompt, type PtyFrame } from "./ptyReview";
import { planScope } from "./runPlan";

const presets = [...catalogPins].filter(([, [, transport]]) => transport === "pty")
  .map(([id, [name]], index) => ({
    id, name, version: "1.0.1", peerRef: (index + 1).toString(16).padStart(64, "0"),
  }));
const ctx = { windowLabel: "main", capabilities: ["run.plan"], acpV2Peer: null, ptyPresets: presets };
const run = { objective: "Explain this example", baseRef: "main", projectId: "example" };

it("requires the exact configured selection for all 37 terminal programs", () => {
  expect(presets).toHaveLength(37);
  expect(readPtyPresets(presets)).toEqual(presets);
  for (const p of presets) {
    const input = { ...run, leadAgent: "pty:" + p.id, ptyPeerRef: p.peerRef };
    expect(planScope(input, ctx)).toEqual(["worktree:read", "pty.review"]);
    for (const leadAgent of [p.id, p.name, "PTY:" + p.id, "pty:" + p.id + " "]) {
      expect(planScope({ ...input, leadAgent }, ctx)).toBeNull();
      expect(planScope({ ...run, leadAgent }, ctx)).toBeNull();
    }
    expect(planScope(input, { ...ctx, ptyPresets: presets.filter((v) => v !== p) })).toBeNull();
    expect(planScope(input, { ...ctx, windowLabel: "other" })).toBeNull();
    expect(planScope(input, { ...ctx, capabilities: [] })).toBeNull();
    expect(planScope({ ...input, allowWrite: true }, ctx)).toBeNull();
    expect(planScope({ ...input, requestModel: true }, ctx)).toBeNull();
  }
});

it("withdraws every configured terminal on a name, binding or transport mismatch", () => {
  const [first, second] = presets;
  const input = { ...run, leadAgent: "pty:" + first.id, ptyPeerRef: first.peerRef };
  for (const patch of [
    { name: first.name }, { id: "other" }, { name: second.name.toLowerCase() },
    { peerRef: first.peerRef }, { peerRef: "0".repeat(64) }, { maxInputs: 0 },
    ...[...catalogPins].filter(([, [, t]]) => t !== "pty").map(([id, [name]]) => ({ id, name })),
  ]) {
    const ptyPresets = [first, { ...second, ...patch }];
    expect(readPtyPresets(ptyPresets)).toEqual([]);
    expect(planScope(input, { ...ctx, ptyPresets })).toBeNull();
  }
});

it("keeps a legacy unknown description passive even if its support field claims otherwise", () => {
  for (const transport of ["json_rpc", "builtin", "stream_json", "acp_v1"]) {
    const row = { id: "example", name: "Example", tier: "tier1", support: "supported", transport };
    expect(readCatalog([row])?.[0]).toMatchObject({ executionBoundary: "not_dispatchable", declaredBoundary: false });
    expect(readCatalog([{ ...row, executionBoundary: "managed_prerequisites" }])).toBeUndefined();
    expect(readCatalog([{ ...row, executionBoundary: "local_inspection" }])).toBeUndefined();
  }
});

it("excludes directional control characters from the one-line prompt", () => {
  for (const marker of ["\u061c", "\u2064", "\u202e"]) {
    expect(validPrompt("sample" + marker + " message")).toBe(false);
  }
});

it("reviews only the approved objective and the matching UUID v4 receipt for each of the 37 terminal entries", () => {
  expect(presets).toHaveLength(37);
  for (const preset of presets) {
    const request = { generation: "g", taskId: "task-" + preset.id, dispatchId: "dispatch-" + preset.id };
    const target = { ...request, preset };
    const session = { ...request, agentId: "pty:" + preset.id, peerRef: preset.peerRef, version: preset.version,
      maxInputs: 1, review: "c".repeat(64) };
    const frame: PtyFrame = { ...session, status: "waiting", canSend: true, prompt: run.objective,
      expiresAtMs: Date.now() + 60000, text: "Ready", bytes: 5, hints: 0, truncated: false, canAccept: false,
      canPropose: false, written: false, writtenCount: 0, turnNano: null, exitCode: null };
    const receipt = { ...session, status: "written", ordinal: 1, operationId: "10000000-0000-4000-8000-000000000000" };
    expect(validFrame(frame, target, undefined, run.objective)).toBe(true);
    expect(validFrame(frame, target, undefined, run.objective + ".")).toBe(false);
    expect(validFrame(frame, target)).toBe(false);
    expect(matchesDecision(receipt, target, frame, "send")).toBe(true);
    for (const patch of [
      { agentId: preset.id }, { ordinal: 2 }, { peerRef: "0".repeat(64) },
      { operationId: "10000000-0000-4000-7000-000000000000" }, { outcome: "succeeded" },
    ]) expect(matchesDecision({ ...receipt, ...patch }, target, frame, "send")).toBe(false);
  }
});

it("distinguishes malformed surrogate halves from literal replacement text and supplementary characters", () => {
  for (const text of ["\ud800", "\udfff"]) expect(validPrompt("Public " + text)).toBe(false);
  expect(validPrompt("Public \ufffd")).toBe(true);
  expect(validPrompt("Public 🧪")).toBe(true);
});
