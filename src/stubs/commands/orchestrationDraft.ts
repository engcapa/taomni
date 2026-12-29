import type { DraftOffer } from "../../lib/orchestration/personalDraft";
import type { MailCommand } from "../../lib/orchestration/personalMail";

type Session = { version?: string; context: string; accountRef: string; expiresAtMs: number; spent?: boolean; draft?: DraftOffer };
const pending = new WeakMap<object, number>();
const dropped = new WeakSet<object>();

export function draftFixture(owner: object, session: Session, cmd: MailCommand) {
  const { context, accountRef } = session;
  const startedAtMs = pending.get(owner);
  if (session.spent) throw new Error("Retired");
  if (cmd.type === "draftStatus" && !session.draft && cmd.accountRef === accountRef) {
    return { context, accountRef, pending: !!startedAtMs };
  }
  if (cmd.type === "reviewDraft" && cmd.accountRef === accountRef && !session.draft) {
    if ((cmd.draft.mode === "inspect") !== !!startedAtMs) throw new Error("Wrong draft operation");
    const draft = cmd.draft.mode === "save" ? structuredClone(cmd.draft) : { mode: "inspect" as const, startedAtMs: startedAtMs! };
    session.draft = {
      context, accountRef, draft, action: "mail.draft", version: session.version ?? "0.1.61", review: crypto.randomUUID(),
      name: "Local sample", expiresAtMs: Math.min(Date.now() + 60000, session.expiresAtMs),
    };
    return structuredClone(session.draft);
  }
  const plan = session.draft;
  if (plan && "review" in cmd && cmd.review === plan.review) {
    const { action, review, expiresAtMs } = plan;
    session.draft = undefined;
    if (cmd.type === "dismissDraft") return { context, review, dismissed: true };
    if (expiresAtMs <= Date.now()) throw new Error("Expired");
    if (cmd.type === "saveDraft" && plan.draft.mode === "save" && !startedAtMs && cmd.confirmed) {
      session.spent = true;
      if (new URLSearchParams(location.search).get("draftLoss") === "1" && !dropped.has(owner)) {
        dropped.add(owner);
        pending.set(owner, Date.now());
        throw new Error("No receipt");
      }
      return { action, review, context, accountRef, expiresAtMs, status: "saved" };
    }
    if (cmd.type === "inspectDraft" && plan.draft.mode === "inspect" && startedAtMs && cmd.confirmed) {
      session.spent = true;
      pending.delete(owner);
      return { action, review, context, accountRef, expiresAtMs, status: "matched" };
    }
  }
  throw new Error("Unavailable");
}
