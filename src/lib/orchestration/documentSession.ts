import catalog from "../../../src-tauri/src/orchestration/worker_sessions/web/pages.json";
import { readDatabaseHistory, type DatabaseRecord } from "./databaseSession";
import { documentOutline, followChapter } from "./localPlan";
import { validModelRoute, type ModelRoute } from "./modelReview";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";

const api = operationApi("orchestration_browser_session");
export type PublicPage = typeof catalog[number];
export type PublicReview = {
  review: string;
  expiresAtMs: number;
  route: ModelRoute;
  target: {
    action: typeof documentOutline | typeof followChapter;
    link?: { page: PublicPage; relation: "prev" | "next" };
    page: PublicPage;
    maxHeadings: number;
    maxBytes: number;
    version: string;
    cliSha256: string;
  };
};
export const documentStates = {
  reading: "orchestration.webReading",
  ready: "orchestration.webReady",
  cancelling: "orchestration.offlineStopping",
  cancelled: "orchestration.webCancelled",
  consumed: "orchestration.webClaimed",
  revoked: "orchestration.webRevoked",
  failed: "orchestration.webFailed",
  route: "orchestration.webRouteFailed",
  interrupted: "orchestration.offlineInterrupted",
  expired: "orchestration.webExpired",
  unconfirmed: "orchestration.offlineUnknown",
} as const;
type DocumentRecord = DatabaseRecord & { state: keyof typeof documentStates };

function approvedPage(page: PublicPage, expected: PublicPage) {
  return fields(page, 3) && page.id === expected.id && page.url === expected.url && page.heading === expected.heading;
}

export function matchesRoute(route: ModelRoute, expected: ModelRoute) {
  return validModelRoute(route) && fields(route, route.mode === "custom" ? 2 : 1) && route.mode === expected.mode
    && (route.mode !== "custom" || (expected.mode === "custom" && route.url === expected.url));
}

export async function availablePages(binding: OperationBinding) {
  if (!binding.dispatchId) throw new Error();
  const reply = await api.request<{ status: string; pages: PublicPage[]; route: ModelRoute }>(binding, { type: "list" }, 3);
  if (reply.status !== "documents" || !Array.isArray(reply.pages) || reply.pages.length !== catalog.length
    || !catalog.every((page, i) => approvedPage(reply.pages[i], page)) || !matchesRoute(reply.route, reply.route)) throw new Error();
  return { pages: reply.pages, route: reply.route };
}

export async function documentHistory(binding: OperationBinding) {
  const items = await readDatabaseHistory(binding, api.request);
  if (!items.every((row): row is DocumentRecord => Object.hasOwn(documentStates, row.state))) throw new Error();
  return items;
}

export function chapterDirection(start: PublicPage, end: PublicPage) {
  const from = catalog.findIndex((item) => approvedPage(start, item));
  const to = catalog.findIndex((item) => approvedPage(end, item));
  if (from < 0 || to < 0 || Math.abs(from - to) !== 1) return undefined;
  return from < to ? "next" : "prev";
}

export async function reviewPage(binding: OperationBinding, page: PublicPage, route: ModelRoute, source?: PublicPage) {
  if (!binding.dispatchId || !catalog.some((item) => approvedPage(page, item)) || !matchesRoute(route, route)) throw new Error();
  const relation = source && chapterDirection(source, page);
  if (source && !relation) throw new Error();
  const command = source ? { type: "followDocument", fromPageId: source.id, pageId: page.id, route }
    : { type: "openDocument", pageId: page.id, route };
  const reply = await api.request<PublicReview & { status: string }>(binding, command, 5);
  const target = reply.target;
  if (reply.status !== "review" || !uuid(reply.review) || !time(reply.expiresAtMs) || reply.expiresAtMs <= Date.now()
    || reply.expiresAtMs > Date.now() + 60_000 || !matchesRoute(reply.route, route) || !fields(target, source ? 7 : 6)
    || target.action !== (source ? followChapter : documentOutline)
    || (source && (!target.link || !fields(target.link, 2) || !approvedPage(target.link.page, source)
      || target.link.relation !== relation))
    || !approvedPage(target.page, page) || target.version !== __APP_VERSION__
    || target.maxHeadings !== 24 || target.maxBytes !== 524288 || typeof target.cliSha256 !== "string"
    || !/^[a-f0-9]{64}$/.test(target.cliSha256) || /^0+$/.test(target.cliSha256)) {
    if (uuid(reply.review)) void api.decide(binding, reply.review, false).catch(() => {});
    throw new Error();
  }
  return { target, route: reply.route, review: reply.review, expiresAtMs: reply.expiresAtMs };
}

export function decideDocument(binding: OperationBinding, offer: PublicReview, allow: boolean) {
  if (!binding.dispatchId || (allow && offer.expiresAtMs <= Date.now())) throw new Error();
  return api.decide(binding, offer.review, allow, false, allow ? offer.target.action === followChapter ? "link" : "document" : undefined);
}

export const withdrawDocument = api.cancel;
