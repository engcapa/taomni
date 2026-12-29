// Renderer coverage only. No filesystem access, real ACL or offline authorization.
export function previewPreviousAgents(args: Record<string, unknown>) {
  const request = args.agentPrevious as Record<string, unknown>;
  if (Object.keys(args).sort().join(" ") !== "agentPrevious path" || args.path !== ""
    || !request || Object.keys(request).sort().join(" ") !== "cancel requestId"
    || typeof request.requestId !== "string" || typeof request.cancel !== "boolean") {
    throw new Error("AGENT_PREVIOUS_INVALID");
  }
  if (request.cancel) return null;
  const fixture = new URLSearchParams(window.location.search).get("agentRestoreFixture");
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
