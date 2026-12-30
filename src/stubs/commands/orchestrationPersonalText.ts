// Renderer-only preview. No Mail host, actual account, user data or file access.
import type { TextRequest, TextReview } from "../../lib/orchestration/personalTextSearch";

export type TextExample = {
  review: TextReview;
  listed: boolean;
  consumed: boolean;
  items: { messageRef: string; subject: string; sample: string }[];
};

export function textExample(
  session: { accountRef: string; context: string; version: string; expiresAtMs: number; text?: TextExample },
  name: string, request: TextRequest,
) {
  const { context, accountRef, version } = session;
  const mode = new URLSearchParams(location.search).get("textSearch");
  if (request.type === "review" && !session.text && request.accountRef === accountRef) {
    const review: TextReview = { context, accountRef, name, version, review: crypto.randomUUID(), folder: request.folder,
      scope: "recentText", maxCandidates: 8, action: "mail.search", expiresAtMs: Math.min(session.expiresAtMs, Date.now() + 60000) };
    session.text = { review, listed: false, consumed: false, items: mode === "empty" ? [] : [
      { messageRef: crypto.randomUUID(), subject: "May planning", sample: "Meet at the west bridge." },
      { messageRef: crypto.randomUUID(), subject: "Workshop time", sample: "Bring the tools." },
      { messageRef: crypto.randomUUID(), subject: "Revised agenda", sample: "Revisit the bridge schedule." },
    ] };
    return review;
  }
  const sample = session.text;
  if (!sample || sample.consumed || sample.review.expiresAtMs <= Date.now()) throw new Error("No text review");
  if (request.type === "list" && request.confirmed && !sample.listed && request.review === sample.review.review) {
    sample.listed = true;
    const items = sample.items.map(({ messageRef, subject }) => ({ messageRef, subject }));
    return { context, review: request.review, scope: "recentText", expiresAtMs: sample.review.expiresAtMs,
      page: { items, limited: true } };
  }
  if (request.type === "find" && sample.listed) {
    const { decision } = request;
    const chosen = sample.items.filter((row) => decision.messageRefs.includes(row.messageRef));
    if (!decision.confirmed || !chosen.length || chosen.length !== decision.messageRefs.length
      || chosen.some((item, i) => item.messageRef !== decision.messageRefs[i])
      || decision.accountRef !== accountRef || decision.folder !== sample.review.folder
      || decision.sourceReview !== sample.review.review) throw new Error("Stale sample");
    sample.consumed = true;
    const matches = chosen.map(({ messageRef, sample: body }) => ({ messageRef, matched: body.includes(decision.query) }));
    if (mode === "incomplete") matches.pop();
    return { context, requestId: decision.requestId, sourceReview: sample.review.review, matches,
      expiresAtMs: sample.review.expiresAtMs };
  }
  throw new Error("Unsupported text sample");
}
