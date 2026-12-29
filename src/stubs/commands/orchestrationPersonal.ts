import type { MailBinding, MailCommand, MailReview } from "../../lib/orchestration/personalMail";

interface Fixture {
  context: string;
  accountRef: string;
  expiresAtMs: number;
  review?: MailReview;
  spent?: boolean;
}

const sessions = new WeakMap<object, Fixture>();

export function personalFixture(args: Record<string, unknown>, owner: { generation: string }) {
  const { context, generation, command } = args.request as MailBinding & { command: MailCommand };
  if (generation !== owner.generation || new URLSearchParams(location.search).get("fleetFixture") !== "personal-mail") {
    throw new Error("Unavailable");
  }
  const name = "Local sample";
  const version = "0.1.61";
  const current = sessions.get(owner);
  if (command.type === "clear") {
    if (current?.context === context) sessions.delete(owner);
    return { context, cleared: true };
  }
  if (command.type === "accounts") {
    const accountRef = crypto.randomUUID();
    const expiresAtMs = Date.now() + 180000;
    sessions.set(owner, { context, accountRef, expiresAtMs });
    return { context, version, accounts: [{ name, accountRef }], expiresAtMs };
  }
  if (!current || context !== current.context || current.expiresAtMs <= Date.now()) throw new Error("Expired");
  if (command.type === "check") return { context, current: true };
  if (command.type === "review" && !current.review && command.accountRef === current.accountRef) {
    const { accountRef, action, query, folder } = command;
    if (folder && folder !== "INBOX") throw new Error("Unavailable");
    current.expiresAtMs = Math.min(current.expiresAtMs, Date.now() + 60000);
    current.review = { context, review: crypto.randomUUID(), version, name, accountRef, action, query, folder,
      expiresAtMs: current.expiresAtMs };
    return current.review;
  }
  if (command.type === "run" && current.review && command.confirmed && command.review === current.review.review && !current.spent) {
    current.spent = true;
    const { action, review, query, expiresAtMs } = current.review;
    const sample = action === "contacts.search"
      ? { name: "River Sample", email: "river@example.org" }
      : { subject: "River research notes" };
    const items = Object.values(sample).some((s) => s?.toLowerCase().includes(query.toLowerCase())) ? [sample] : [];
    return { context, action, review, page: { items, limited: action === "mail.search" }, expiresAtMs };
  }
  throw new Error("Unavailable");
}
