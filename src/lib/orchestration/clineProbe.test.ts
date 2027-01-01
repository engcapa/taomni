import { expect, it, vi } from "vitest";
import { clineReceipt, type ClineAction, type ClineOperation } from "./clineProbe";
import { validIsolation, type Probe } from "./isolationReport";

const scope: ClineOperation = { generation: "profile", subscriptionId: "sub", operationId: "job" };
const candidate = {
  agentName: "cline", package: "@cline/cli-linux-x64", version: "3.0.65", bytes: 150000000,
  sha256: "d".repeat(64), programRef: "7".repeat(64), validForMs: 90000,
  reviewId: "ff2e1c00-f87b-4005-887a-732513aa0d00",
};
const approve: ClineAction = {
  action: "open", reviewId: candidate.reviewId, programRef: candidate.programRef, checkPlan: true, approved: true,
};
const begin = { action: "review" } as const;
const ready = { ...scope, status: "review", review: candidate };
const observation = { stage: "opened", exit: "clean", loadSession: true, planMode: "confirmed" };
const receipt = { reviewId: candidate.reviewId, programRef: candidate.programRef, checkPlan: true, observation };
const confirmed = { ...scope, status: "completed", receipt };
const observe = (o: unknown) => clineReceipt({ ...confirmed, receipt: { ...receipt, observation: o } }, scope, approve);

it("only accepts a complete Cline target from the same caller with an independent digest", () => {
  expect(clineReceipt(ready, scope, begin)).toEqual({ status: "review", review: candidate });
  for (const extra of [
    { generation: "other" }, { subscriptionId: "new" }, { operationId: "old" }, { path: "/secret" }, { status: "completed" },
  ]) expect(clineReceipt({ ...ready, ...extra }, scope, begin)).toBeNull();
  for (const change of [
    { agentName: "cline " }, { package: "cline" }, { version: "3.0.66" }, { path: "/opt/service" },
    { validForMs: 90001 }, { bytes: 0 }, { bytes: 120.5 }, { bytes: 256 * 1024 * 1024 + 1 },
    { sha256: "0".repeat(64) }, { programRef: candidate.sha256 }, { programRef: "C".repeat(64) },
    { reviewId: "old" }, { reviewId: candidate.reviewId.toUpperCase() }, { reviewId: undefined },
  ]) expect(clineReceipt({ ...ready, review: { ...candidate, ...change } }, scope, begin)).toBeNull();
});

it("requires the original program, review, control and operation together for a final receipt", () => {
  expect(clineReceipt(confirmed, scope, approve)).toEqual({ status: "completed", observation });
  for (const altered of [
    { programRef: "2".repeat(64) }, { reviewId: "x" }, { checkPlan: false },
    { approved: true }, { raw: "sensitive" }, { observation: null },
  ]) expect(clineReceipt({ ...confirmed, receipt: { ...receipt, ...altered } }, scope, approve)).toBeNull();
  expect(clineReceipt({ ...confirmed, operationId: "unrelated" }, scope, approve)).toBeNull();
  expect(clineReceipt(confirmed, scope, { action: "cancel" })).toBeNull();
  expect(clineReceipt(confirmed, scope, begin)).toBeNull();
  expect(clineReceipt(ready, scope, approve)).toBeNull();
});

it("checks every accepted mode against the native success and explicit consent", () => {
  for (const planMode of ["notOffered", "alreadyPlan", "acknowledged", "confirmed", "refused"]) {
    expect(observe({ ...observation, planMode })).not.toBeNull();
  }
  expect(observe({ ...observation, planMode: "notRequested" })).toBeNull();
  const without = { ...confirmed, receipt: { ...receipt, checkPlan: false } };
  expect(clineReceipt(without, scope, { ...approve, checkPlan: false })).toBeNull();
  expect(clineReceipt({ ...without, receipt: { ...without.receipt, observation: {
    ...observation, planMode: "notRequested",
  } } }, scope, { ...approve, checkPlan: false })).not.toBeNull();
  for (const change of [
    { planMode: "supported" }, { loadSession: 1 }, { exit: "failed" },
    { exit: "notStarted" }, { exit: "unconfirmed" }, { stage: "cancelled" }, { sessionId: "secret" },
  ]) expect(observe({ ...observation, ...change })).toBeNull();
});

it("separates authentication, protocol rejection and unconfirmed exits without granting capabilities", () => {
  for (const stage of ["authenticationRequired", "sessionDenied"]) {
    expect(observe({ ...observation, stage, planMode: null })).not.toBeNull();
    expect(observe({ ...observation, stage, planMode: null, exit: "failed" })).toBeNull();
  }
  const none = { stage: "exitUnconfirmed", exit: "unconfirmed", loadSession: null, planMode: null };
  expect(observe(none)).not.toBeNull();
  for (const stage of ["identityMismatch", "protocolMismatch", "programChanged", "isolationFailed",
    "launchFailed", "cancelled", "timedOut", "exitFailed"]) {
    const exit = ["isolationFailed", "launchFailed", "programChanged"].includes(stage) ? "notStarted" : "failed";
    expect(observe({ ...none, stage, exit })).not.toBeNull();
    expect(observe({ ...none, stage, exit, loadSession: false })).toBeNull();
    expect(observe({ ...none, stage })).toBeNull();
  }
  expect(observe({ ...none, exit: "clean" })).toBeNull();
});

it("never lets review, cancellation or partial responses act as execution evidence", () => {
  for (const status of ["discarded", "cancelRequested", "notActive", "quarantined"]) {
    const frame = { ...scope, status };
    expect(clineReceipt(frame, scope, { action: "cancel" })).toEqual({ status });
    expect(clineReceipt(frame, scope, approve)).toBeNull();
  }
  for (const status of ["unconfigured", "programMismatch", "readTimeout", "busy", "cancelled", "quarantined"]) {
    expect(clineReceipt({ ...scope, status }, scope, begin)).toEqual({ status });
    expect(clineReceipt({ ...scope, status, message: "sensitive" }, scope, begin)).toBeNull();
  }
  for (const bad of [null, [], 1, false, "{}", { ...scope, status: "ok" }]) {
    expect(clineReceipt(bad, scope, begin)).toBeNull();
  }
});

it("keeps the reviewed program and observed result independent of a reused IPC object", () => {
  const raw = structuredClone(ready);
  const decision = clineReceipt(raw, scope, begin);
  raw.review.programRef = "8".repeat(64);
  raw.review.sha256 = "0".repeat(64);
  expect(decision).toEqual({ status: "review", review: candidate });
  const answer = structuredClone(confirmed);
  const result = clineReceipt(answer, scope, approve);
  answer.receipt.observation.stage = "isolationFailed";
  answer.receipt.observation.loadSession = false;
  expect(result).toEqual({ status: "completed", observation });
});

const linux: Probe = {
  platform: "linux-x86_64", processTreeControl: "unverified", filesystemSandbox: "supported",
  networkIsolation: "supported", evidenceVersion: "probe.linux-bwrap.v3",
};

it("accepts both independent bwrap checks, partial readings and the passive fallback", () => {
  for (const filesystemSandbox of ["unverified", "supported"] as const) {
    for (const networkIsolation of ["unverified", "supported"] as const) {
      const probe = { ...linux, filesystemSandbox, networkIsolation, notes: ["local diagnostics"] };
      expect(validIsolation({ probe })).toBe(true);
      expect(validIsolation({ probe: { ...probe, platform: "linux-aarch64" } })).toBe(true);
    }
  }
  const base = { ...linux, filesystemSandbox: "unverified", networkIsolation: "unverified" } as const;
  for (const evidenceVersion of ["probe.v2", "earlier.probe"]) {
    expect(validIsolation({ probe: { ...base, evidenceVersion } })).toBe(true);
  }
});

it("rejects positive signals from passive, unknown, cross-platform and mixed reports", () => {
  const old = { platform: "linux", evidenceVersion: "probe.test", processTreeControl: "supported",
    filesystemSandbox: "unverified", networkIsolation: "unsupported" } as const;
  expect(validIsolation({ probe: old })).toBe(false);
  for (const patch of [
    { evidenceVersion: "probe.v2" }, { evidenceVersion: "probe.linux-bwrap.v2" },
    { evidenceVersion: "probe.linux-bwrap.v4" }, { evidenceVersion: "other" },
    { processTreeControl: "supported" }, { platform: "windows-x86_64" }, { platform: "macos" },
    { notes: ["checked", false] }, { providerAdmitted: true },
  ]) expect(validIsolation({ probe: { ...linux, ...patch } as Probe })).toBe(false);
  const mixed = { probe: linux, provider: "enabled" };
  expect(validIsolation(mixed)).toBe(false);
});

it("keeps a browser example outside the native isolation boundary", () => {
  const probe = { ...linux, evidenceVersion: "example-only" };
  expect(validIsolation({ probe })).toBe(true);
  try {
    vi.stubGlobal("__TAURI_INTERNALS__", {});
    expect(validIsolation({ probe })).toBe(false);
    expect(validIsolation({ probe: linux })).toBe(true);
  } finally {
    vi.unstubAllGlobals();
  }
});

it("R2454 requires exact Linux mount results and their summary independently of networking", () => {
  for (let bits = 0; bits < 16; bits++) {
    const mounts = { worktree: !!(bits & 1), hidden: !!(bits & 2), readOnly: !!(bits & 4), cleaned: !!(bits & 8) };
    for (const filesystemSandbox of ["supported", "unverified"] as const) {
      for (const networkIsolation of ["supported", "unverified"] as const) {
        const probe = { ...linux, evidenceVersion: "probe.linux-bwrap.v4", filesystemSandbox, networkIsolation };
        const valid = (mounts.worktree || (!mounts.hidden && !mounts.readOnly))
          && (filesystemSandbox === "supported") === (bits === 15);
        expect(validIsolation({ probe, mounts })).toBe(valid);
        expect(validIsolation({ probe: { ...probe, platform: "linux-aarch64" }, mounts })).toBe(valid);
        expect(validIsolation({ probe })).toBe(false);
        expect(validIsolation({ probe: { ...probe, platform: "windows-x86_64" }, mounts })).toBe(false);
        expect(validIsolation({ probe: { ...probe, processTreeControl: "supported" }, mounts })).toBe(false);
        expect(validIsolation({ probe: linux, mounts })).toBe(false);
      }
    }
  }
});

it("R2454 rejects partial, malformed, mixed and native example receipts", () => {
  const probe = { ...linux, evidenceVersion: "probe.linux-bwrap.v4" };
  const mounts = { worktree: true, hidden: true, readOnly: true, cleaned: true };
  for (const wrong of [null, {}, [], { ...mounts, cleaned: 1 }, { ...mounts, hidden: undefined },
    { ...mounts, source: "path" }, { worktree: true, hidden: true, readOnly: true }]) {
    expect(validIsolation({ probe, mounts: wrong as typeof mounts })).toBe(false);
  }
  const mixed = { probe, mounts, helper: {} };
  expect(validIsolation(mixed as unknown as Parameters<typeof validIsolation>[0])).toBe(false);
  const example = { probe: { ...linux, evidenceVersion: "example-only" }, mounts };
  expect(validIsolation(example)).toBe(true);
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  try {
    expect(validIsolation(example)).toBe(false);
    expect(validIsolation({ probe, mounts })).toBe(true);
  } finally {
    vi.unstubAllGlobals();
  }
});
