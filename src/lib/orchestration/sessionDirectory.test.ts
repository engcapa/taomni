import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { listPublicProfiles } from "./publicProfile";
import type { Available, ProfileAudience } from "./publicProfileWire";
import { groupConsentDigest, groupPage } from "./publicProfiles";
import {
  authorizeDirectory, directoryDigest, directoryHistory, directoryPage, dismissDirectory, followDirectory, isPurpose,
  matchesSelection, purposes, reviewDirectory, revokeDirectory,
  type DirectoryOffer, type DirectoryReceipt, type DirectoryTarget, type Purpose,
} from "./sessionDirectory";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  invoke.mockReset();
});
afterEach(() => { vi.unstubAllGlobals(); });

const roles = Object.keys(purposes).filter(isPurpose);

function example(count = 2) {
  const now = Date.now();
  const target = { subscriptionId: "sub", context: crypto.randomUUID(), taskId: "task", dispatchId: "dispatch", generation: "g" };
  const who: ProfileAudience = { ...target, runId: "run-1", agentId: "Codex" };
  const sources: Available[] = Array.from({ length: count }, (_, i) => ({
    operationId: crypto.randomUUID(), name: "Dev · Sample " + i, status: "matches",
    action: i === 0 ? "session.create" : "session.duplicate", authorizedAtMs: now - 10000 * (i + 1),
  }));
  const selected: DirectoryTarget[] = sources.map((source, index) => ({ source, purpose: roles[index % 8] }));
  const offer: DirectoryOffer = {
    ...who, review: crypto.randomUUID(), expiresAtMs: now + 60000, status: "review",
    profiles: selected.map(({ source, purpose }) => ({
      profileOperationId: source.operationId, name: source.name, purpose, protocol: "Browser",
      developmentOnly: true, hasCredentials: false,
    })),
  };
  const consent = new Map<string, Purpose>();
  for (const item of selected) consent.set(item.source.operationId, item.purpose);
  const started = { ...target, status: "started", review: offer.review, operationId: crypto.randomUUID(), expiresAtMs: offer.expiresAtMs };
  const record: DirectoryReceipt = { operationId: started.operationId, dispatchId: target.dispatchId, state: "ready",
    pagesReleased: 1, startedAtMs: now - 2000, updatedAtMs: now, expiresAtMs: offer.expiresAtMs };
  return { who, target, sources, selected, offer, consent, started, record };
}

it("keeps the owner directory IPC independent from the single and group disclosure contracts", async () => {
  const { who, target, sources } = example();
  invoke.mockResolvedValue({ ...target, status: "profiles", items: sources, after: null, more: false });
  expect((await directoryPage(who, [])).items).toEqual(sources);
  expect((await listPublicProfiles(who)).items).toEqual(sources);
  expect((await groupPage(who, [])).items).toEqual(sources);
  expect(invoke.mock.calls.map(([, args]) => args.request.profile.type)).toEqual(["shareDirectory", "share", "shareNames"]);
  expect(invoke.mock.calls[0]).toEqual(["orchestration_browser_session", { request: {
    generation: "g", subscriptionId: "sub", profile: { type: "shareDirectory",
      request: { context: target.context, taskId: "task", dispatchId: "dispatch", command: { type: "list", after: null } } },
  } }]);
});

it("refuses reordered source pages, credential-like text and replacement of a previously selected entry", async () => {
  const { who, target, sources: [a, b, c], selected } = example(3);
  const reply = { ...target, status: "profiles", after: b.operationId, more: false };
  for (const items of [[a], [b], [c, c], [{ ...c, name: a.name }], [{ ...c, name: "Dev · ghp_secret" }],
    [{ ...c, name: "Dev · lease-test" }], [{ ...c, host: "private" }], [{ ...c, status: "missing" }]]) {
    invoke.mockResolvedValueOnce({ ...reply, items });
    await expect(directoryPage(who, [selected[0]], b)).rejects.toThrow();
  }
  for (const change of [{ action: "session.duplicate" }, { authorizedAtMs: a.authorizedAtMs - 1 }, { name: "Dev · Other" }]) {
    invoke.mockResolvedValueOnce({ ...reply, after: null, items: [{ ...a, ...change }] });
    await expect(directoryPage(who, [selected[0]])).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...reply, items: [c] });
  expect((await directoryPage(who, [selected[0]], b)).items).toEqual([c]);
});

it("limits plans to distinct public categories and exact 2–8 owner decisions", async () => {
  expect(roles).toEqual(["frontend", "api", "docs", "admin", "preview", "testing", "monitoring", "sandbox"]);
  for (const invalid of ["API", "ssh", "meta", "constructor", "__proto__", "", "docs ", null]) {
    expect(isPurpose(invalid)).toBe(false);
  }
  const { who, selected: [first, second] } = example();
  for (const invalid of [[], [first], example(9).selected, [first, first],
    [first, { ...second, purpose: first.purpose }], [first, { ...second, source: first.source }],
    [first, { ...second, source: { ...second.source, name: first.source.name } }],
    [first, { ...second, source: { ...second.source, operationId: "fake" } }]]) {
    expect(matchesSelection(invalid, 2)).toBe(false);
    await expect(reviewDirectory(who, invalid)).rejects.toThrow();
  }
  await expect(reviewDirectory({ ...who, dispatchId: null }, [first, second])).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("sends only the original decisions and categories before validation of a complete offer", async () => {
  const { who, selected, offer } = example(8);
  invoke.mockResolvedValueOnce(offer).mockResolvedValueOnce(offer);
  expect(await reviewDirectory(who, selected)).toEqual(offer);
  expect(await reviewDirectory(who, selected, offer)).toEqual(offer);
  const commands = invoke.mock.calls.map(([, args]) => args.request.profile.request.command);
  expect(commands).toEqual([{ type: "reviewDirectory",
    targets: selected.map((t) => ({ profileOperationId: t.source.operationId, purpose: t.purpose })) },
  { type: "check", review: offer.review }]);
  expect(JSON.stringify(commands)).not.toContain("Dev ·");
});

it("rejects a mismatched last name, category, recipient or hidden field even on authoritative recheck", async () => {
  const { who, selected, offer } = example(3);
  const profiles = offer.profiles;
  for (const change of [
    { subscriptionId: "other" }, { taskId: "other" }, { runId: "other" }, { dispatchId: "other" }, { generation: "other" },
    { agentId: "other" }, { context: crypto.randomUUID() }, { review: crypto.randomUUID() }, { expiresAtMs: offer.expiresAtMs - 1 },
    { profiles: profiles.slice(1) }, { profiles: profiles.slice().reverse() }, { entry: crypto.randomUUID() },
    ...[{ name: "Dev · Other" }, { purpose: "api" }, { hasCredentials: true }, { protocol: "SSH" },
      { port: 8443 }, { profileOperationId: profiles[1].profileOperationId }]
      .map((patch) => ({ profiles: [profiles[0], profiles[1], { ...profiles[2], ...patch }] })),
  ]) {
    invoke.mockResolvedValueOnce({ ...offer, ...change });
    await expect(reviewDirectory(who, selected, offer)).rejects.toThrow();
  }
});

it("commits the original subscription, page size, one-choice limit and complete ordered display", async () => {
  const { who, target, selected, offer, consent, started } = example(8);
  const sent = vi.fn();
  const { createHash } = await vi.importActual<{
    createHash(name: string): { update(input: string): { digest(encoding: "hex"): string } };
  }>("node:crypto");
  const data = ["public-development-directory-v1", "g", "sub", "run-1", "task", "dispatch", "Codex",
    target.context, offer.review, offer.expiresAtMs, 2, 1,
    selected.map((t) => [t.source.operationId, t.purpose, t.source.name, "Browser", true, false])];
  const digest = createHash("sha256").update(JSON.stringify(data)).digest("hex");
  expect(await directoryDigest(offer)).toBe(digest);
  expect(await groupConsentDigest(offer)).not.toBe(digest);
  invoke.mockResolvedValueOnce(started);
  expect(await authorizeDirectory(who, selected, offer, consent, true, () => true, sent)).toEqual({ operationId: started.operationId, expiresAtMs: started.expiresAtMs });
  expect(sent).toHaveBeenCalledTimes(1);
  expect(invoke.mock.calls[0][1].request.profile.request.command).toEqual({
    type: "startDirectory", review: offer.review, confirmed: true, singleChoice: true,
    approved: selected.map((t) => ({ profileOperationId: t.source.operationId, purpose: t.purpose, publicNameOnly: true })),
    previewDigest: digest,
  });
});

it("forbids partial consent, changed pairings and invalidation while computing the commitment", async () => {
  const { who, selected, offer, consent } = example();
  const submit = vi.fn();
  for (const partial of [new Map<string, Purpose>(), new Map(consent).set(selected[0].source.operationId, "api"),
    new Map(consent).set("extra", "docs")]) {
    await expect(authorizeDirectory(who, selected, offer, partial, true, () => true, submit)).rejects.toThrow();
  }
  await expect(authorizeDirectory(who, selected, offer, consent, false, () => true, submit)).rejects.toThrow();
  let hits = 0;
  await expect(authorizeDirectory(who, selected, offer, consent, true, () => ++hits === 1, submit)).rejects.toThrow();
  const pending = authorizeDirectory(who, selected, offer, consent, true, () => true, submit);
  offer.profiles[1].purpose = "preview";
  await expect(pending).rejects.toThrow();
  expect(submit).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalled();
});

it("does not accept an unrelated start receipt, operation collision or extended lifetime", async () => {
  const { who, selected, offer, consent, started } = example();
  const submit = vi.fn();
  const invalid = [{ operationId: offer.review }, { operationId: offer.context }, { operationId: selected[1].source.operationId },
    { expiresAtMs: offer.expiresAtMs + 1 }, { status: "ready" }, { review: crypto.randomUUID() }, { entry: "unexpected" }];
  for (const change of invalid) {
    invoke.mockResolvedValueOnce({ ...started, ...change });
    await expect(authorizeDirectory(who, selected, offer, consent, true, () => true, submit)).rejects.toThrow();
  }
  expect(submit).toHaveBeenCalledTimes(invalid.length);
  expect(invoke).toHaveBeenCalledTimes(invalid.length);
});

it("reads only bounded page counts, keeps unknown records withdrawable and rejects extra fields", async () => {
  const { target, who, record } = example();
  const base = { ...target, status: "history" };
  for (const pagesReleased of [0, 1, 4, null]) {
    invoke.mockResolvedValueOnce({ ...base, items: [{ ...record, pagesReleased }] });
    expect((await directoryHistory(who))[0].pagesReleased).toBe(pagesReleased);
  }
  for (const extra of [
    { pagesReleased: -1 }, { pagesReleased: 5 }, { pagesReleased: 0.1 }, { pagesReleased: "2" },
    { state: "consumed", pagesReleased: 0 }, { state: "reading", pagesReleased: 1 }, { items: [] }, { state: "new" },
    ...["cancelled", "cancelling", "interrupted", "failed", "unconfirmed"].map((state) => ({ state, pagesReleased: 1 })),
    ...["consumed", "ready"].map((state) => ({ state, expiresAtMs: record.updatedAtMs })),
  ]) {
    invoke.mockResolvedValueOnce({ ...base, items: [{ ...record, ...extra }] });
    await expect(directoryHistory(who)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...base, items: [record, { ...record, operationId: crypto.randomUUID() }] });
  await expect(directoryHistory(who)).rejects.toThrow();
});

it("requires the matching withdrawal and dismissal target on the dedicated route", async () => {
  const { target, who, record, offer } = example();
  invoke.mockResolvedValueOnce({ ...target, status: "revoked", operationId: offer.review });
  await expect(revokeDirectory(who, record.operationId)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...target, status: "dismissed", review: offer.review });
  await dismissDirectory(who, offer.review);
  expect(invoke.mock.calls.map(([, args]) => args.request.profile.type)).toEqual(["shareDirectory", "shareDirectory"]);
});

it("retains each grant's own page ceiling even when polls skip intermediate states", () => {
  for (let count = 2; count <= 8; count++) {
    const { record, who } = example(count);
    const grant = { operationId: record.operationId, count };
    const reviewing = followDirectory([], [{ ...record, state: "reading", pagesReleased: 0 }], who.dispatchId, grant);
    const limit = Math.ceil(count / 2);
    const selected: DirectoryReceipt = { ...record, state: "consumed", pagesReleased: limit };
    expect(followDirectory(reviewing, [selected], who.dispatchId)[0].released).toBe(limit);
    const tooMany = { ...selected, pagesReleased: limit + 1 };
    expect(() => followDirectory([], [tooMany], who.dispatchId, grant)).toThrow();
    expect(() => followDirectory(reviewing, [tooMany], who.dispatchId)).toThrow();
  }
});

it("keeps a release count through an unknown observation and a concurrent final page", () => {
  const { record, who } = example(7);
  const live = followDirectory([], [{ ...record, pagesReleased: 3 }], who.dispatchId, { operationId: record.operationId, count: 7 });
  const unknown = followDirectory(live, [{ ...record, pagesReleased: null }], who.dispatchId);
  expect(unknown[0].receipt.pagesReleased).toBeNull();
  for (const state of ["ready", "consumed", "expired", "revoked"] as const) {
    expect(() => followDirectory(unknown, [{ ...record, state, pagesReleased: 2 }], who.dispatchId)).toThrow();
    expect(followDirectory(unknown, [{ ...record, state, pagesReleased: 4 }], who.dispatchId)[0].released).toBe(4);
  }
  expect(followDirectory(unknown, [{ ...record, state: "revoked", pagesReleased: null }], who.dispatchId)[0].receipt)
    .toMatchObject({ state: "revoked", pagesReleased: null });
});

it("rejects changed identities, backwards transitions and rewriting a closed grant after an unreadable count", () => {
  const { record, who } = example(4);
  const active = followDirectory([], [record], who.dispatchId);
  for (const change of [
    { operationId: crypto.randomUUID() }, { dispatchId: "other" }, { startedAtMs: record.startedAtMs + 1 },
    { updatedAtMs: record.updatedAtMs + 1 }, { updatedAtMs: record.updatedAtMs - 1 },
    { expiresAtMs: record.expiresAtMs - 1 }, { state: "reading" as const }, { state: "cancelling" as const },
  ]) expect(() => followDirectory(active, [{ ...record, ...change }], who.dispatchId)).toThrow();
  expect(() => followDirectory(active, [], who.dispatchId)).toThrow();
  const closed: DirectoryReceipt = { ...record, state: "consumed" };
  const terminal = followDirectory(active, [closed], who.dispatchId);
  const unavailable = followDirectory(terminal, [{ ...closed, pagesReleased: null }], who.dispatchId);
  expect(() => followDirectory(unavailable, [{ ...closed, pagesReleased: 2 }], who.dispatchId)).toThrow();
  expect(() => followDirectory(terminal, [record], who.dispatchId)).toThrow();
  expect(followDirectory(unavailable, [closed], who.dispatchId)).toEqual(terminal);
  const next = { ...record, operationId: crypto.randomUUID(), pagesReleased: 0 };
  expect(followDirectory(terminal, [next, closed], who.dispatchId).map((item) => item.released)).toEqual([0, 1]);
});

it("allows cancellation to finish without accepting a resumed or consumed grant", () => {
  const { record, who } = example();
  const waiting: DirectoryReceipt = { ...record, state: "cancelling", pagesReleased: 0 };
  const previous = followDirectory([], [waiting], who.dispatchId);
  for (const state of ["cancelled", "interrupted", "revoked"] as const) {
    expect(followDirectory(previous, [{ ...waiting, state }], who.dispatchId)[0].receipt.state).toBe(state);
  }
  expect(() => followDirectory(previous, [record], who.dispatchId)).toThrow();
  expect(() => followDirectory(previous, [{ ...record, state: "consumed" }], who.dispatchId)).toThrow();
});
