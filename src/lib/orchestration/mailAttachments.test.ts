import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invokeOrchestration, resetOrchestrationStub } from "../../stubs/commands/orchestration";
import {
  attachmentFolder, attachmentLabel, inspectAttachments, listAttachments, previewAttachments,
  type AttachmentList, type AttachmentOffer, type AttachmentRow,
} from "./mailAttachments";
import { localAccounts } from "./personalMail";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const url = window.location.href;
const endpoint = "orchestration_personal_mail";
const partCalls = () => invoke.mock.calls.filter(([name, args]) =>
  name === endpoint && args.request.command.type === "attachmentInfo");

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=personal-mail&attachmentInfo=sample");
  let serial = 0;
  vi.spyOn(crypto, "randomUUID").mockImplementation(() =>
    ("01d72778-65d4-4a80-8e09-" + String(++serial).padStart(12, "0")) as ReturnType<Crypto["randomUUID"]>);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  vi.restoreAllMocks();
  window.history.replaceState({}, "", url);
});

async function account() {
  const binding = { generation: "browser-stub-gen-1", context: crypto.randomUUID() };
  const accounts = await localAccounts(binding);
  return { binding, accounts, account: accounts.accounts[0] };
}

async function selected() {
  const source = await account();
  const offer = await previewAttachments(source, "INBOX");
  const list = await listAttachments(source, offer);
  return { source, offer, list, chosen: list.page.items.slice(0, 2) };
}

it("accepts a safe local alias and one literal IMAP folder without allowing addresses, file suffixes or traversal", async () => {
  for (const bad of ["", " a", "a ", "-", "file.pdf", "../folder", "*", "a@b.com", "a\u202eb", "token=x", "INBOX/"]) {
    expect(attachmentLabel(bad)).toBe(false);
    expect(attachmentFolder(bad)).toBe(false);
  }
  expect(attachmentFolder("会议/Cache 2026")).toBe(true);
  expect(attachmentFolder("a".repeat(129))).toBe(false);
  const source = await account();
  await expect(previewAttachments(source, "../INBOX")).rejects.toThrow();
  source.account.name = "inbox@example.test";
  await expect(previewAttachments(source, "INBOX")).rejects.toThrow();
  expect(partCalls()).toHaveLength(0);
});

it("ties preview to the original account, exact folder, approved version and fixed scope", async () => {
  for (const patch of [
    { action: "mail.read" }, { scope: "recentText" }, { version: "0.1.62" }, { name: "Other" },
    { accountRef: crypto.randomUUID() }, { context: crypto.randomUUID() }, { folder: "Other" },
    { expiresAtMs: Date.now() + 180_000 }, { maxCandidates: 9 }, { messageId: "hidden" },
  ]) {
    const source = await account();
    invoke.mockImplementationOnce(async (cmd, args) => ({
      ...await invokeOrchestration<AttachmentOffer>(cmd, args), ...patch,
    }));
    await expect(previewAttachments(source, "INBOX")).rejects.toThrow();
  }
});

it("requires a single-use original header offer and rejects hidden fields or impossible candidate order", async () => {
  for (const fault of ["extra", "oversize", "UID", "duplicate", "position", "count", "date", "order", "review", "expiry"]) {
    const source = await account();
    const offer = await previewAttachments(source, "INBOX");
    await expect(listAttachments(source, structuredClone(offer))).rejects.toThrow();
    invoke.mockImplementationOnce(async (cmd, args) => {
      const list = await invokeOrchestration<AttachmentList>(cmd, args);
      const rows = list.page.items;
      if (fault === "extra") Object.assign(rows[0], { subject: "hidden" });
      if (fault === "oversize") rows.push(rows[0]);
      if (fault === "UID") rows[0].messageRef = "1234";
      if (fault === "duplicate") rows[1].messageRef = rows[0].messageRef;
      if (fault === "position") rows[1].position = 1;
      if (fault === "count") rows[0].attachmentCount = 9;
      if (fault === "date") rows[1].sentAtMs++;
      if (fault === "order") rows.reverse();
      if (fault === "review") list.review = crypto.randomUUID();
      if (fault === "expiry") list.expiresAtMs--;
      return list;
    });
    await expect(listAttachments(source, offer)).rejects.toThrow();
    await expect(listAttachments(source, offer)).rejects.toThrow();
  }
  expect(partCalls()).toHaveLength(20);
});

it("sends only a strict ordered subsequence and consumes the decision before attempting release", async () => {
  for (const fault of ["empty", "duplicate", "order", "count", "extra", "alias", "changed", "generation"]) {
    const { source, offer, list, chosen } = await selected();
    const values = structuredClone(chosen);
    if (fault === "empty") values.splice(0);
    if (fault === "duplicate") values[1] = values[0];
    if (fault === "order") values.reverse();
    if (fault === "count") values[0].attachmentCount++;
    if (fault === "extra") Object.assign(values[0], { path: "/tmp" });
    if (fault === "alias") source.account.name = "Other";
    if (fault === "changed") list.page.items[3].sentAtMs -= 1000;
    if (fault === "generation") source.binding.generation = "another";
    await expect(inspectAttachments(source, offer, list, values)).rejects.toThrow();
    await expect(inspectAttachments(source, offer, list, chosen)).rejects.toThrow();
  }
  expect(partCalls()).toHaveLength(16);
});

it("rejects every reordered, truncated, substituted, overlong or unsafe receipt without a second call", async () => {
  for (const fault of ["context", "review", "request", "expired", "scope", "missing", "order", "recipient",
    "name", "uid", "type", "size", "bytes", "part", "count", "lost"]) {
    const { source, offer, list, chosen } = await selected();
    invoke.mockImplementationOnce(async (cmd, args) => {
      const reply = await invokeOrchestration<{
        items: AttachmentRow[]; scope: string; requestId: string; sourceReview: string; context: string; expiresAtMs: number;
      }>(cmd, args);
      const rows = reply.items;
      if (fault === "context") reply.context = crypto.randomUUID();
      if (fault === "review") reply.sourceReview = crypto.randomUUID();
      if (fault === "request") reply.requestId = crypto.randomUUID();
      if (fault === "expired") reply.expiresAtMs--;
      if (fault === "scope") reply.scope = "recentText";
      if (fault === "missing") rows.pop();
      if (fault === "order") rows.reverse();
      if (fault === "recipient") Object.assign(rows[0], { to: "unsafe" });
      if (fault === "name") Object.assign(rows[0].parts[0], { name: "unsafe" });
      if (fault === "uid") Object.assign(rows[0].choice, { uid: 7 });
      if (fault === "type") Object.assign(rows[0].parts[0], { kind: "text/html" });
      if (fault === "size") rows[0].parts[0].bytes = 64 * 1024 * 1024 + 1;
      if (fault === "bytes") rows[0].parts[0].bytes = 0;
      if (fault === "part") rows[0].parts.reverse();
      if (fault === "count") rows[0].parts.pop();
      if (fault === "lost") throw new Error("No ack");
      return reply;
    });
    await expect(inspectAttachments(source, offer, list, chosen)).rejects.toThrow();
    await expect(inspectAttachments(source, offer, list, chosen)).rejects.toThrow();
  }
  expect(partCalls()).toHaveLength(48);
});

it("keeps only approved local choices and recognized kinds under the original authority", async () => {
  const { source, offer, list, chosen } = await selected();
  const output = await inspectAttachments(source, offer, list, chosen);
  expect(output).toEqual([
    { choice: chosen[0], parts: [{ position: 1, kind: "pdf", bytes: 1240 }, { position: 2, kind: "png", bytes: 68 }] },
    { choice: chosen[1], parts: [{ position: 1, kind: "text", bytes: 1241 }] },
  ]);
  await expect(inspectAttachments(source, offer, list, chosen)).rejects.toThrow();
  expect(partCalls().map(([, arg]) => arg.request.command.request.type)).toEqual(["review", "list", "inspect"]);
  const decision = partCalls()[2][1].request.command.request.decision;
  expect(decision).toEqual({ requestId: expect.any(String), choices: chosen, confirmed: true,
    accountRef: offer.accountRef, sourceReview: offer.review, folder: "INBOX" });
});
