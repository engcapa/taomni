import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { SessionConfig } from "../ipc";
import {
  approveBookmark, checkBookmark, dismissBookmark, publicBookmark, reviewBookmark, saveBookmark, validCopyChoice,
  type CopyChoice, type CopyReview,
} from "./libraryCopy";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const options = JSON.stringify({ customIcon: "", autoConnect: false, shortcut: "", description: "",
  tags: "public-development", disableAiWrite: true });
const id = (n: number) => "b34bd250-e4af-432d-a2b0-76408a35bc0" + n;
const now = 1_750_000_000_000;
const row: SessionConfig = {
  id: id(1), name: "Dev Atlas", session_type: "Browser", port: 0, group_path: null,
  host: "http://127.0.0.1:5173/", username: null, auth_method: "None",
  options_json: options, created_at: now / 1000, updated_at: now / 1000, last_connected_at: null, sort_order: 0,
};
const choice: CopyChoice = {
  selected: { sessionId: row.id, label: "Atlas", port: 5173, createdAt: row.created_at }, label: "Preview",
};
const owner = { generation: "case", subscriptionId: "owner" };
const receipt = { operationId: id(2), copyId: id(3), binding: "f".repeat(64), issuedAtMs: now };
const entry = { name: "Dev · Preview", address: row.host, protocol: "Browser", port: 5173,
  developmentOnly: true, hasCredentials: false };
const source = { name: row.name, address: row.host, protocol: "Browser", port: 5173, sessionId: row.id,
  tag: "public-development", createdAt: row.created_at, lastConnectedAt: null };
const base = { ...owner, receipt, source, entry, opened: false, overwroteExisting: false, workerGrant: false, aiWriteDisabled: true };
const first = { ...base, status: "source", review: id(4), expiresAtMs: now + 90_000 };
const second = { ...first, status: "copy", review: id(5) };
const saved = { ...base, status: "saved", review: id(5) };
const matched = { ...base, status: "matched" };
const pending = (): CopyReview => ({
  choice, target: owner, receipt, review: id(5), status: "copy", expiresAtMs: now + 90_000,
});
const actions = () => invoke.mock.calls.map(([, args]) => args.request.publicCopy);

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(now + 1000);
  invoke.mockReset();
});
afterEach(() => { vi.useRealTimers(); });

it("recognizes only the editor's exact explicit configuration and projects only four public fields", () => {
  expect(publicBookmark(row)).toEqual(choice.selected);
  expect(publicBookmark(undefined)).toBeUndefined();
  for (const changed of [
    { name: "dev Atlas" }, { name: "Dev · Atlas" }, { name: "Dev vault:123" }, { name: "Dev 二" },
    { session_type: "SSH" }, { group_path: "" }, { username: "" }, { auth_method: "Password" }, { port: 80 },
    { last_connected_at: 0 }, { last_connected_at: row.created_at }, { created_at: 0 }, { updated_at: 1 },
    { sort_order: 1 }, { extra: null }, { id: "old" }, { id: row.id.toUpperCase() },
  ]) expect(publicBookmark({ ...row, ...changed } as SessionConfig)).toBeUndefined();
});

it("does not normalize a URL alias, credentials, route, fragment, query, suffix, whitespace or port", () => {
  for (const host of [
    "http://localhost:5173/", "http://127.0.0.1:05173/", "http://127.0.0.1:65536/",
    "http://127.0.0.1:1023/", "http://127.0.0.1:5173", "http://user:pass@127.0.0.1:5173/",
    "http://127.0.0.1:5173@other/", "https://127.0.0.1:5173/", row.host + "?", row.host + "#",
    row.host + "x", row.host + "\n", row.host + " ", "file:///home/secret",
  ]) expect(publicBookmark({ ...row, host })).toBeUndefined();
  for (const port of [1024, 9999, 65535]) {
    expect(publicBookmark({ ...row, host: "http://127.0.0.1:" + port + "/" })?.port).toBe(port);
  }
});

it("rejects extra, missing, duplicated or unsafe options instead of parsing their values", () => {
  for (const options_json of [
    "{}", " " + options, options.replace("true", "false"), options.replace("false", "true"),
    options.replace("public-development", ""), options.replace("public-development", "public-development,private"),
    options.replace("{", '{"tags":"private",'), options.replace("{", '{"passwordRef":"vault:value",'),
    options.replace("{", '{"proxy":"secret",'), options.replace("true}", 'true,"disableAiWrite":false}'),
  ]) expect(publicBookmark({ ...row, options_json })).toBeUndefined();
});

it("never sends the old session object, an epoch, unrestricted settings or a malformed selection", async () => {
  for (const label of ["", "Atlas", "ATLAS", "Changed room", "dev/", "name\r", "name ", "abc@domain",
    "ABCDEF1234567890123456789", "sk-testtesttest", "ghp_abcd", "AIzaabcd", "AKIA0000000000"]) {
    expect(validCopyChoice({ ...choice, label })).toBe(false);
  }
  const invalid = [
    { ...choice, selected: row }, { ...choice, token: "secret" },
    { ...choice, selected: { ...choice.selected, address: row.host } },
    { ...choice, selected: { ...choice.selected, port: "5173" } },
    { ...choice, selected: { ...choice.selected, createdAt: now } },
  ];
  for (const value of invalid) await expect(reviewBookmark(owner, value as unknown as CopyChoice)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce(first);
  await reviewBookmark({ ...owner, epoch: 4 } as typeof owner, choice);
  expect(invoke).toHaveBeenCalledWith("orchestration_browser_session", {
    request: { ...owner, publicCopy: { type: "inspect", ...choice } },
  });
});

it("requires independent source and copy approvals bound to the original author and candidate", async () => {
  invoke.mockResolvedValueOnce(first).mockResolvedValueOnce(second).mockResolvedValueOnce(saved);
  const checked = await reviewBookmark(owner, choice);
  await expect(saveBookmark(owner, choice, checked, true)).rejects.toThrow();
  await expect(approveBookmark(owner, choice, checked, false, true)).rejects.toThrow();
  await expect(approveBookmark(owner, choice, checked, true, false)).rejects.toThrow();
  await expect(approveBookmark(owner, { ...choice, label: "Other" }, checked, true, true)).rejects.toThrow();
  const reviewed = await approveBookmark(owner, choice, checked, true, true);
  await expect(saveBookmark(owner, choice, reviewed, false)).rejects.toThrow();
  await expect(saveBookmark({ ...owner, generation: "new" }, choice, reviewed, true)).rejects.toThrow();
  await expect(saveBookmark(owner, { ...choice, selected: { ...choice.selected, port: 4321 } }, reviewed, true)).rejects.toThrow();
  expect(await saveBookmark(owner, choice, reviewed, true)).toEqual({ status: "saved", receipt });
  expect(actions()).toEqual([
    { type: "inspect", ...choice },
    { type: "approveSource", operationId: id(2), review: id(4), binding: receipt.binding,
      publicDevelopment: true, acknowledgeHistory: true },
    { type: "confirm", operationId: id(2), review: id(5), binding: receipt.binding,
      saveInLibrary: true, noConnection: true },
  ]);
});

it("rejects mismatched or enlarged public source and copy projections", async () => {
  for (const patch of [
    { status: "copy" }, { generation: "new" }, { subscriptionId: "other" }, { fields: [] }, { entry: null },
    { opened: true }, { workerGrant: true }, { aiWriteDisabled: false }, { overwroteExisting: true },
    ...[{ address: row.host + "private" }, { username: "name" }, { createdAt: row.created_at + 1 },
      { protocol: "FTP" }, { sessionId: id(6) }, { lastConnectedAt: 1 }, { tag: "private" }, { name: "Dev Other" },
    ].map((part) => ({ source: { ...source, ...part } })),
    ...[{ protocol: "File" }, { hasCredentials: true }, { developmentOnly: false }, { operationId: "other" },
      { name: "Dev · Different" }, { address: row.host + "?" }, { port: "5173" },
    ].map((part) => ({ entry: { ...entry, ...part } })),
  ]) {
    invoke.mockResolvedValueOnce({ ...first, ...patch });
    await expect(reviewBookmark(owner, choice)).rejects.toThrow("Unverified local copy");
  }
});

it("keeps the original 90 second window and requires fresh unique identifiers and a lowercase digest", async () => {
  for (const patch of [
    { review: id(1) }, { review: id(2) }, { review: id(3) }, { review: "unknown" }, { expiresAtMs: now + 91_000 },
    ...[{ binding: "A".repeat(64) }, { binding: "d".repeat(63) }, { binding: "d".repeat(64) + "\n" },
      { copyId: id(1) }, { operationId: id(3) }, { copyId: "existing" }, { approved: true },
      { issuedAtMs: now - 1 }, { issuedAtMs: now + 3000 },
    ].map((part) => ({ receipt: { ...receipt, ...part } })),
  ]) {
    invoke.mockResolvedValueOnce({ ...first, ...patch });
    await expect(reviewBookmark(owner, choice)).rejects.toThrow();
  }
  vi.setSystemTime(now + 90_000);
  await expect(saveBookmark(owner, choice, pending(), true)).rejects.toThrow();
  expect(actions().every((item) => item.type === "inspect")).toBe(true);
});

it("rejects source-ticket replay and altered issued bindings before displaying the second consent", async () => {
  invoke.mockResolvedValueOnce(first);
  const approved = await reviewBookmark(owner, choice);
  for (const changed of [
    { review: first.review }, { status: "source" }, { receipt: { ...receipt, binding: "a".repeat(64) } },
    { receipt: { ...receipt, operationId: id(7) } }, { receipt: { ...receipt, copyId: id(6) } },
  ]) {
    invoke.mockResolvedValueOnce({ ...second, ...changed });
    await expect(approveBookmark(owner, choice, approved, true, true)).rejects.toThrow();
  }
});

it("never accepts an authorization, readback or changed receipt as a save acknowledgement", async () => {
  for (const value of [
    second, matched, { ...saved, workerGrant: true }, { ...saved, review: id(4) },
    { ...saved, receipt: { ...receipt, copyId: id(6) } }, { ...saved, source: { ...source, port: 3131 } },
  ]) {
    invoke.mockResolvedValueOnce(value);
    await expect(saveBookmark(owner, choice, pending(), true)).rejects.toThrow();
  }
});

it("checks a lost receipt without resubmitting a save even after the approval expires", async () => {
  vi.setSystemTime(now + 180_000);
  invoke.mockResolvedValueOnce(matched).mockResolvedValueOnce(saved);
  expect(await checkBookmark(owner, choice, pending())).toEqual({ status: "matched", receipt });
  await expect(checkBookmark(owner, choice, pending())).rejects.toThrow();
  await expect(checkBookmark({ ...owner, subscriptionId: "other" }, choice, pending())).rejects.toThrow();
  expect(actions()).toEqual(Array.from({ length: 2 }, () => ({ type: "readBack", ...choice, receipt })));
});

it("cancels precisely the held stage without sending names, port, source id or receipt contents", async () => {
  const ack = { ...owner, status: "dismissed", review: second.review, operationId: receipt.operationId };
  invoke.mockResolvedValueOnce(ack).mockResolvedValueOnce({ ...ack, operationId: id(6) });
  await dismissBookmark(owner, pending());
  await expect(dismissBookmark(owner, pending())).rejects.toThrow();
  await expect(dismissBookmark({ ...owner, generation: "changed" }, pending())).rejects.toThrow();
  expect(actions()).toEqual(Array.from({ length: 2 }, () => ({ type: "dismiss", review: id(5), operationId: id(2) })));
});
