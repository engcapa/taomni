// Deterministic renderer example. No HTML is loaded or sent.
import pages from "../../../src-tauri/src/orchestration/worker_sessions/web/pages.json";
import { chapterDirection } from "../../lib/orchestration/documentSession";
import type { ModelRoute } from "../../lib/orchestration/modelReview";

type Ticket = { review: string; deadline: number; route: ModelRoute };
type Example = { review?: Ticket; started?: number; operation?: string; withdrawn?: boolean; route?: ModelRoute };
const examples = new WeakMap<object, Map<string, Example>>();

export function documentExample(state: { generation: string }, args: Record<string, unknown>) {
  const query = new URLSearchParams(location.search);
  const { generation, taskId, dispatchId, command } = args.request as {
    generation: string; taskId: string; dispatchId: string;
    command: { type: string; pageId: string; fromPageId?: string; acknowledgePublicLink?: boolean; route: ModelRoute; operationId: string; review: string;
      confirmed: boolean; acknowledgePublicDocument: boolean };
  };
  const linked = query.get("fleetFixture") === "public-link";
  if ((!linked && query.get("fleetFixture") !== "public-document") || generation !== state.generation
    || !["T-141", "T-142"].includes(taskId) || dispatchId !== "disp-" + taskId.slice(2)) throw new Error();
  const base = { generation, taskId, dispatchId };
  const sessions = examples.get(state) ?? new Map<string, Example>();
  examples.set(state, sessions);
  const sample = sessions.get(taskId) ?? {};
  sessions.set(taskId, sample);
  const now = Date.now();
  if (command.type === "list") return { ...base, status: "documents", pages, route: sample.route ?? { mode: "settings" } };
  if (command.type === "history") {
    const start = sample.started;
    return { ...base, status: "history", items: start ? [{
      dispatchId, operationId: sample.operation, startedAtMs: start, updatedAtMs: now, expiresAtMs: start + 90_000,
      state: sample.withdrawn ? "revoked" : now > start + 90_000 ? "expired" : "ready",
    }] : [] };
  }
  if (command.type === (linked ? "followDocument" : "openDocument")) {
    const page = pages.find((item) => item.id === command.pageId);
    if (!page) throw new Error();
    const from = pages.find((item) => item.id === command.fromPageId);
    const relation = from && chapterDirection(from, page);
    if (linked && !relation) throw new Error();
    const review = crypto.randomUUID();
    sample.review = { review, deadline: now + 60_000, route: command.route };
    return { ...base, status: "review", expiresAtMs: sample.review.deadline, review, route: command.route,
      target: { page: query.has("stalePage") ? { ...page, url: "https://invalid.example/" } : page,
        ...(linked ? { link: { page: from, relation: query.has("staleLink") ? "invalid" : relation } } : {}),
        action: linked ? "browser.click" : "browser.snapshot", version: __APP_VERSION__, cliSha256: "b".repeat(64), maxHeadings: 24, maxBytes: 524288 } };
  }
  if (command.type === "cancel" && sample.operation && command.operationId === sample.operation && !sample.withdrawn) {
    sample.withdrawn = true;
    return { ...base, status: "revoked", operationId: sample.operation };
  }
  const review = sample.review;
  if (!review || command.review !== review.review || now >= review.deadline) throw new Error();
  sample.review = undefined;
  if (command.type === "dismiss") return { ...base, status: "dismissed", review: review.review };
  if (command.type !== "start" || !command.confirmed || (linked
    ? !command.acknowledgePublicLink || command.acknowledgePublicDocument
    : !command.acknowledgePublicDocument || command.acknowledgePublicLink)) throw new Error();
  sample.started = now;
  sample.withdrawn = false;
  sample.route = review.route;
  sample.operation = crypto.randomUUID();
  return { ...base, status: "started", operationId: sample.operation, review: review.review, expiresAtMs: now + 90_000 };
}
