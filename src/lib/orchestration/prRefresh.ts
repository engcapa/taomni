import { orchestrationRequest } from "./ipc";
import { type ModelRoute, validModelRoute } from "./modelReview";
import { parsePrChecks, type PrPage, type PrTarget, validPr } from "./prChecks";
import { fields, time, uuid } from "./workerOperation";

export interface PrReview {
  status: "review";
  ticket: string;
  target: PrTarget;
  head: string;
  route: ModelRoute;
  authenticated: boolean;
  expiresAtMs: number;
}

type Operation = { type: "review" } | { type: "stop"; ticket: string }
  | { type: "fetch"; ticket: string; head: string; confirmed: true; route: ModelRoute }
  | { type: "next"; ticket: string; offset: number };

type Result = PrReview | { status: "stopped"; ticket: string; target: PrTarget } | { status: "manual"; page: PrPage };

const failures = new Map([
  ["orch.error.prReadBusy", "checksRemoteBusy"],
  ["orch.error.prRateLimited", "checksRemoteRate"],
  ["orch.error.prCredentialUnavailable", "checksRemoteCredential"],
  ["orch.error.proxyUnavailable", "checksRemoteProxy"],
  ["orch.error.prHeadChanged", "checksRemoteMoved"],
  ["orch.error.prReadUnavailable", "checksRemoteNetwork"],
]);

class ReadFailure extends Error {}

export function refreshFailure(err: unknown) {
  return err instanceof ReadFailure ? err.message : "checksRemoteInvalid";
}

function matches(a: PrTarget, b: PrTarget) {
  return fields(a, 5) && a.generation === b.generation && a.repoId === b.repoId && a.runId === b.runId
    && a.taskId === b.taskId && a.prNumber === b.prNumber;
}

function routeValid(route: ModelRoute) {
  return validModelRoute(route) && fields(route, route.mode === "custom" ? 2 : 1);
}

async function request(target: PrTarget, operation: Operation) {
  const id = "pr-manual-" + crypto.randomUUID();
  if (!fields(target, 5) || !validPr(target.repoId, String(target.prNumber))
    || !target.runId || !target.taskId || !target.generation) throw new Error();
  const reply = await orchestrationRequest<Result>("pr.watch", { mode: "manual", target, operation }, id);
  if (reply?.requestId !== id) throw new Error();
  if (reply.ok === false) {
    const message = failures.get(reply.error?.messageKey ?? "");
    if (message) throw new ReadFailure(message);
    throw new Error();
  }
  if (!fields(reply, 4) || reply.ok !== true || typeof reply.seq !== "string" || !/^(0|[1-9]\d{0,19})$/.test(reply.seq)
    || BigInt(reply.seq) > 18446744073709551615n || !reply.result) throw new Error();
  return { ...reply, result: reply.result };
}

export async function reviewPr(target: PrTarget) {
  const { result } = await request(target, { type: "review" });
  const now = Date.now();
  if (result.status !== "review" || !fields(result, 7) || !matches(result.target, target)
    || !uuid(result.ticket) || typeof result.head !== "string" || !/^[0-9a-f]{40}$/.test(result.head)
    || !routeValid(result.route) || typeof result.authenticated !== "boolean"
    || !time(result.expiresAtMs) || result.expiresAtMs <= now || result.expiresAtMs > now + 60_000) throw new Error();
  return result;
}

export async function stopPr(view: PrReview) {
  const { result } = await request(view.target, { type: "stop", ticket: view.ticket });
  if (result.status !== "stopped" || !fields(result, 3) || !matches(result.target, view.target)
    || result.ticket !== view.ticket) throw new Error();
}

export async function refreshPr(view: PrReview, route: ModelRoute, prior?: PrPage) {
  const { ticket, head, target } = view;
  if (!routeValid(route) || !uuid(ticket) || (!prior && Date.now() >= view.expiresAtMs)
    || (prior && (prior.head !== head || prior.report?.ticket !== ticket
      || !prior.report.next || prior.report.expiresAtMs <= Date.now()))) throw new Error();
  const reply = await request(target, prior?.report?.next
    ? { type: "next", ticket, offset: prior.report.next }
    : { type: "fetch", ticket, head, confirmed: true, route });
  const body = reply.result;
  if (!fields(body, 2) || body.status !== "manual") throw new Error();
  return parsePrChecks({ ...reply, result: body.page }, reply.requestId, target, prior, Date.now(), view);
}
