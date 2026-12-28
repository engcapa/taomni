// Browser review only. No local files, profile, or deletion authority.
const key = (n: number) => "d17701b5-0833-4e1e-9fda-" + n.toString().padStart(12, "0");

export function undoExpiryFixture(args: Record<string, unknown>, generation: string, state: { copyPreview?: string }) {
  const request = args.request as { generation: string; runId: string;
    command: { type: string; previewId?: string; id?: string; confirmed?: boolean } };
  const { runId, command } = request;
  const fixture = new URLSearchParams(window.location.search);
  if (fixture.get("fleetFixture") !== "archived-run" || fixture.get("undoCopies") !== "1"
    || runId !== "run-billing-1" || generation !== request.generation) throw new Error();
  const binding = { runId, generation };
  if (command.type !== "preview" && (!state.copyPreview || command.previewId !== state.copyPreview)) throw new Error();
  if (command.type === "dismiss") {
    state.copyPreview = undefined;
    return { ...binding, status: "dismissed", previewId: command.previewId };
  }
  if (command.type !== "preview" && command.type !== "next") throw new Error();
  const more = command.type === "preview";
  state.copyPreview = crypto.randomUUID();
  const states = more ? ["available", "staged", "missing", "blocked", ...Array(6).fill("retained")] : ["blocked"];
  const now = Date.now();
  return { ...binding, status: "preview", previewId: state.copyPreview, contentDays: 30,
    more, expiresAtMs: now + 60000, items: states.map((state, index) => ({
      id: key(more ? index + 1 : 11), taskId: "T-143", state, copy: index === 1 ? "beforeUndo" : "beforeEdit",
      bytes: state === "available" || state === "staged" ? 1024 : null,
      eligibleAtMs: state === "retained" ? now + 100000 : now - 50000,
    })) };
}
