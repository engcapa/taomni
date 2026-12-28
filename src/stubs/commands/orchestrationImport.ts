// Opt-in, renderer-only recovery example. No user directory or raw record.
type State = { importStatusRead?: boolean; };

export const importExample = () => new URLSearchParams(window.location.search).get("fleetFixture") === "usage-import";
const ticket = "0121d710-a220-42df-b3e4-28c48416d972";
const requestId = "usage-scan-875ea09e-0f5f-420a-988b-e6d92649d248";
const report = { filesScanned: 1, recordsUpserted: 64, malformedLinesSkipped: 0,
  partialLinesDeferred: 0, symlinksSkipped: 1, cancelled: false };

export function usageImportStatus(args: Record<string, unknown>, generation: string, state: State) {
  if (!importExample() || args.generation !== generation) throw new Error();
  const stale = !state.importStatusRead && new URLSearchParams(window.location.search).get("statusFailure") === "1";
  state.importStatusRead = true;
  return { generation: stale ? "old-generation" : generation, windowLabel: "main", job: {
    ticket, requestId, provider: "auto", phase: "interrupted", batches: 1, updatedAtMs: Date.now() - 300000,
    committedBytes: "8192", report: { ...report },
  } };
}

const review = "a".repeat(64);
export function directoryExample(args: Record<string, unknown>, generation: string) {
  if (!importExample() || args.generation !== generation || args.directory !== "/logs/example") throw new Error();
  return { requestId: args.requestId, generation, windowLabel: "main", review };
}

export function resumeFixture(params: Record<string, unknown>, id: string) {
  if (params.directoryReview !== review || params.resumeTicket !== ticket || params.provider !== "auto") throw new Error();
  return { ok: false, requestId: id, error: { messageKey: "orch.error.scanSourceChanged" } };
}
