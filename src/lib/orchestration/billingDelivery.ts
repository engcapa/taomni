import { exact, inboxRequest, validPage, type PageReview, type Source } from "./billingInbox";
import { fields, time, uuid } from "./workerOperation";

export interface DeliveryTarget {
  generation: string;
  source: Source;
}

export interface DeliveryWindow {
  status: "listening" | "received";
  challenge: string;
  generation: string;
  before: Source;
  issuedAtMs: number;
  expiresAtMs: number;
}

export type DeliveryReview = PageReview & { challenge: string };
type Applied = Omit<DeliveryReview, "expiresAtMs" | "status"> & { status: "applied" };

function call<T>({ generation, source }: DeliveryTarget, operation: Record<string, unknown>) {
  if (!generation || !exact(source, source) || Number(source.sequence) === Number.MAX_SAFE_INTEGER) {
    throw new Error();
  }
  return inboxRequest<T>(generation, {
    type: "receive", sourceRef: source.sourceRef, after: source.headSha256, operation,
  });
}

function validWindow(target: DeliveryTarget, slot: DeliveryWindow) {
  const now = Date.now();
  return fields(slot, 6) && (slot.status === "listening" || slot.status === "received")
    && uuid(slot.challenge) && slot.generation === target.generation && exact(slot.before, target.source)
    && time(slot.issuedAtMs) && slot.issuedAtMs <= now && time(slot.expiresAtMs)
    && slot.expiresAtMs === slot.issuedAtMs + 300000 && slot.expiresAtMs > now;
}

function validReview(target: DeliveryTarget, slot: DeliveryWindow, view: DeliveryReview) {
  return validWindow(target, slot) && slot.status === "received" && fields(view, 8)
    && view.generation === target.generation && view.status === "review"
    && view.challenge === slot.challenge && uuid(view.review) && view.review !== slot.challenge
    && time(view.expiresAtMs) && view.expiresAtMs <= slot.expiresAtMs && view.expiresAtMs > Date.now()
    && view.expiresAtMs <= Date.now() + 120000 && validPage(view, target.source);
}

export async function openDelivery(target: DeliveryTarget) {
  const slot = await call<DeliveryWindow>(target, { type: "open", confirmed: true });
  if (!validWindow(target, slot) || slot.status !== "listening") throw new Error();
  return slot;
}

export async function deliveryStatus(target: DeliveryTarget, previous: DeliveryWindow) {
  if (!validWindow(target, previous)) throw new Error();
  const slot = await call<DeliveryWindow>(target, { type: "status", challenge: previous.challenge });
  if (!validWindow(target, slot) || slot.challenge !== previous.challenge || slot.issuedAtMs !== previous.issuedAtMs
    || (previous.status === "received" && slot.status !== "received")) throw new Error();
  return slot;
}

export async function stopDelivery(target: DeliveryTarget, previous: DeliveryWindow) {
  // Expiry and teardown still need to discard the original in-memory page.
  if (!uuid(previous.challenge) || previous.generation !== target.generation || !exact(previous.before, target.source)) {
    throw new Error();
  }
  const result = await call<{ status: string; generation: string; challenge: string }>(
    target, { type: "stop", challenge: previous.challenge },
  );
  if (!fields(result, 3) || result.status !== "stopped" || result.generation !== target.generation
    || result.challenge !== previous.challenge) throw new Error();
}

export async function reviewDelivery(target: DeliveryTarget, slot: DeliveryWindow) {
  if (!validWindow(target, slot) || slot.status !== "received") throw new Error();
  const view = await call<DeliveryReview>(target, { type: "review", challenge: slot.challenge });
  if (!validReview(target, slot, view)) throw new Error();
  return view;
}

export async function applyDelivery(target: DeliveryTarget, slot: DeliveryWindow, view: DeliveryReview) {
  if (!validReview(target, slot, view)) throw new Error();
  const receipt = await call<Applied>(target, {
    type: "apply", challenge: slot.challenge, review: view.review, confirmed: true,
  });
  if (!fields(receipt, 7) || receipt.status !== "applied" || receipt.generation !== target.generation
    || receipt.review !== view.review || receipt.challenge !== slot.challenge || !exact(receipt.next, view.next)
    || !validPage(receipt, target.source, view.summary)) throw new Error();
  return receipt;
}
