// Renderer coverage only. No filesystem access, real ACL or offline authorization.
let waiting: { id: string; finish: () => void } | undefined;
let cancelled = false;

export function previewPreviousAgents(args: Record<string, unknown>) {
  const request = args.agentPrevious as Record<string, unknown>;
  const parents = request?.lookup === "restoreParents";
  const expected = parents ? "cancel lookup requestId" : "cancel requestId";
  if (Object.keys(args).sort().join(" ") !== "agentPrevious path" || args.path !== ""
    || !request || Object.keys(request).sort().join(" ") !== expected
    || typeof request.requestId !== "string" || typeof request.cancel !== "boolean") {
    throw new Error("AGENT_PREVIOUS_INVALID");
  }
  if (request.cancel) {
    if (parents && waiting?.id === request.requestId) {
      cancelled = true;
      waiting.finish();
      waiting = undefined;
    }
    return null;
  }
  const fixture = new URLSearchParams(window.location.search).get("agentRestoreFixture");
  if (parents) {
    const id = request.requestId;
    if (fixture === "parent-cancel" && !cancelled) {
      // Hold the first read until the matching withdrawal. A subsequent
      // read can prove recovery without a timer or a real permission test.
      waiting?.finish();
      return new Promise<null>((resolve) => { waiting = { id, finish: () => resolve(null) }; });
    }
    if (fixture === "parent-unavailable") throw new Error("AGENT_PREVIOUS_UNAVAILABLE");
    const rows = Array.from({ length: fixture === "parents" || fixture === "parent-cancel" ? 12 : 0 }, (_, index) => {
      const n = index + 1;
      return {
        id: String(n).padStart(8, "0") + "-65e0-4ca7-9af2-6981a8e5bc83",
        files: n === 1 ? ["orchestration.db", "orchestration.db-wal"] : ["orchestration.db"],
        databaseBytes: String(n * 4096),
        numberedFiles: n === 2 ? 0 : n + 1,
        numberedBytes: String(n === 2 ? 0 : n * 1000),
        changeDirectory: n === 1 || n === 11,
      };
    });
    return {
      scope: "agent-restore-parent-list", requestId: request.requestId, parents: rows,
      needsPrevious: rows.length ? 3 : 0, empty: rows.length ? 1 : 0,
      blocked: rows.length ? 2 : 0, backupsReadShared: fixture === "parent-root",
    };
  }
  if (fixture === "previous-unavailable") throw new Error("AGENT_PREVIOUS_UNAVAILABLE");
  const copies = Array.from({ length: fixture === "previous" ? 12 : 0 }, (_, index) => {
    const value = index + 1;
    return {
      id: String(value).padStart(8, "0") + "-65e0-4ca7-9af2-6981a8e5bc83",
      databaseBytes: String(value * 4096),
      files: value === 1 ? ["orchestration.db", "orchestration.db-wal"] : ["orchestration.db"],
      changeFiles: value === 1 ? ["orchestration.db-wal"] : value === 12 ? ["orchestration.db"] : [],
      changeDirectory: value === 1 || value === 11,
      outerReadShared: value === 1,
    };
  });
  return { scope: "agent-previous-list", requestId: request.requestId, copies,
    blocked: copies.length ? 1 : 0, empty: copies.length ? 2 : 0 };
}
