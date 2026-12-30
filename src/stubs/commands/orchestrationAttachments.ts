// Synthetic renderer contract only. No cache or Mail host is contacted.
import type {
  AttachmentChoice, AttachmentOffer, AttachmentRequest, AttachmentRow,
} from "../../lib/orchestration/mailAttachments";

export interface AttachmentSample {
  offer: AttachmentOffer;
  choices: AttachmentChoice[];
  listed: boolean;
  used: boolean;
}
interface Session {
  accountRef: string;
  context: string;
  version: string;
  expiresAtMs: number;
  attachments?: AttachmentSample;
}

const kinds = ["pdf", "text", "png", "jpeg", "docx", "xlsx", "pptx", "text"] as const;
const refused = () => new Error("orch.error.personalMailUnavailable");

export function attachmentExample(current: Session, name: string, request: AttachmentRequest) {
  const mode = new URLSearchParams(location.search).get("attachmentInfo");
  const { accountRef, context, version } = current;
  if (request.type === "review") {
    if (current.attachments || accountRef !== request.accountRef) throw refused();
    const offer: AttachmentOffer = {
      context, name, version, accountRef, review: crypto.randomUUID(), folder: request.folder, maxCandidates: 8,
      scope: "attachmentHeaders", action: "mail.search", expiresAtMs: Math.min(current.expiresAtMs, Date.now() + 60_000),
    };
    const choices = (mode === "empty" ? [] : [1, 3, 4, 7, 9, 11, 23, 31]).map((position, n) => ({
      position, messageRef: crypto.randomUUID(), sentAtMs: Date.UTC(2026, 3, 1, 10) - n * 60_000,
      attachmentCount: n === 0 ? 2 : 1,
    }));
    current.attachments = { offer, choices, listed: false, used: false };
    return { ...offer };
  }
  const sample = current.attachments;
  if (!sample || sample.used || sample.offer.expiresAtMs <= Date.now()) throw refused();
  const { review, expiresAtMs, folder, scope } = sample.offer;
  if (request.type === "list") {
    if (request.review !== review || !request.confirmed || sample.listed) throw refused();
    sample.listed = true;
    return { context, scope, review, expiresAtMs, page: { items: structuredClone(sample.choices), limited: true } };
  }
  const input = request.decision;
  if (!input.confirmed || input.accountRef !== accountRef || input.sourceReview !== review || folder !== input.folder
    || !sample.listed || !input.choices.length) throw refused();
  sample.used = true;
  const indexes = sample.choices.map((choice, index) => ({ choice, index }))
    .filter(({ choice }) => input.choices.some((row) => row.messageRef === choice.messageRef));
  if (indexes.length !== input.choices.length || mode === "changed") throw refused();
  const items: AttachmentRow[] = indexes.map(({ choice, index }, n) => {
    if (JSON.stringify(input.choices[n]) !== JSON.stringify(choice)) throw refused();
    const row: AttachmentRow = { choice: { ...choice }, parts: [{ position: 1, kind: kinds[index], bytes: 1240 + index }] };
    if (index === 0) row.parts.push({ position: 2, kind: "png", bytes: 68 });
    return row;
  });
  if (mode === "swapped") items.reverse();
  if (mode === "incomplete") items.pop();
  return { context, requestId: input.requestId, sourceReview: review, expiresAtMs, scope: "attachmentMetadata", items };
}
