import {
  utcDay, validCostScope, type CostAction, type CostJob, type CostView,
} from "../../lib/orchestration/costReport";

type Fixture = { view: CostView; polls: number };
const fixtures = new WeakMap<object, Fixture>();
let counter = 0;

function finish(job: CostJob) {
  const { provider, startMs, endMs } = job.selection;
  job.pages = 2;
  job.bytes = 768;
  job.total = 768;
  job.status = "ready";
  const length = (endMs - startMs) / utcDay;
  job.summary = {
    reportedDays: length === 1 ? 1 : 2,
    refreshedAtMs: provider === "anthropic" ? Date.now() : null,
    days: Array.from({ length }, (_, index) => ({
      startMs: startMs + index * utcDay,
      amountNano: index === 0 ? "1234500000" : index === 1 ? "-50000000" : null,
      listNano: index === 0 ? "2000000000" : index === 1 ? "0" : null,
    })),
    amountNano: length === 1 ? "1234500000" : "1184500000",
    listNano: "2000000000",
  };
}

// Never accept a key in a browser exercise. The native service deliberately
// has no "exercise" command, so this fixture cannot authorize a real read.
export function costFixture(args: Record<string, unknown>, state: { generation: string }) {
  const { generation, command } = args.request as { generation: string; command: CostAction };
  if (generation !== state.generation || command.type === "start") throw new Error("Invalid cost preview");
  const fixture: Fixture = fixtures.get(state) ?? {
    view: { generation, route: { mode: "settings" }, job: null, previewOnly: true }, polls: 0,
  };
  fixtures.set(state, fixture);
  const { view } = fixture;
  const job = view.job;
  if (command.type === "review") {
    if (job || !validCostScope(command.selection)) throw new Error("Invalid scope");
    fixture.polls = 0;
    view.job = {
      review: "11111111-2222-4333-8444-" + String(++counter).padStart(12, "0"),
      selection: command.selection, route: command.route, expiresAtMs: Date.now() + 90000,
      status: "pending", reason: null, summary: null, pages: 0, bytes: 0, total: null,
    };
  } else if (command.type === "status") {
    if (job?.status === "pending" && job.selection.project === "proj_recheck" && fixture.polls++ < 2) {
      // Exercise repeated incompatible status replies without changing the
      // original pending projection or sending any data to a provider.
      return structuredClone({ ...view, job: { ...job, selection: { ...job.selection, project: "proj_unrelated" } } });
    }
    if (job?.status === "reading" && ++fixture.polls >= 2 && job.selection.project !== "proj_pause") finish(job);
  } else if (!job || command.review !== job.review) {
    throw new Error("Missing preview");
  } else if (command.type === "clear") {
    view.job = null;
  } else if (command.type === "cancel") {
    job.status = "cancelled";
    job.summary = null;
  } else if (job.status === "pending") {
    view.route = job.route;
    fixture.polls = 0;
    if (job.selection.project === "proj_rejected") {
      job.status = "failed";
      job.reason = "route";
    } else {
      job.status = "reading";
      job.bytes = 128;
    }
  }
  return structuredClone(view);
}
