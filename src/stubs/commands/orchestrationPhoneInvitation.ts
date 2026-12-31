// Browser-only rehearsal. No device challenge or invitation leaves this stub.
import type { StubState } from "./orchestrationSeed";
import type { OrchestrationRun } from "../../lib/orchestration/ipc";

export function phoneInvitationFixture(state: StubState, params: Record<string, unknown>, requestId: string) {
  const query = new URLSearchParams(window.location.search);
  const scenario = query.get("phoneOffer");
  if (query.get("fleetFixture") !== "run-tools" || (scenario !== "review" && scenario !== "answered")) return;
  const run = state.runs.find((row) => row.id === params.runId);
  const stale = { ok: false, requestId, error: { code: "PREVIEW_STALE", messageKey: "orch.error.handoverStale" } };
  const deviceId = "preview-trusted-phone";
  if (!run || run.projectId !== params.targetDir || params.deviceId !== deviceId) return stale;
  const previous = run.mobileHandover;
  const now = Date.now();
  function replace(receipt: NonNullable<OrchestrationRun["mobileHandover"]>) {
    state.runs = state.runs.map((row) => row === run ? { ...row, mobileHandover: receipt } : row);
  }
  if (params.decision === "offer" && previous?.state !== "pending") {
    const id = `phone-preview-${state.seq}`;
    replace({ id, deviceId, targetDir: run.projectId, direction: "mobile", expires: now + 300_000, state: "pending" });
    return { ok: true, requestId, seq: String(state.seq), result: { id, runId: run.id, direction: "mobile", state: "pending" } };
  }
  if (!previous || previous.direction !== "mobile" || previous.state !== "pending"
    || params.decision !== "withdraw" || previous.id !== params.id || previous.expires <= now) return stale;
  if (scenario === "answered") {
    replace({ ...previous, state: "accepted" });
    return stale;
  }
  replace({ ...previous, state: "revoked" });
  return { ok: true, requestId, seq: String(state.seq),
    result: { id: previous.id, runId: run.id, direction: "mobile", state: "revoked" } };
}
