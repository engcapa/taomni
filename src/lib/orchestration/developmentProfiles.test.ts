import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { devProfileFixture } from "../../stubs/commands/orchestrationDevProfiles";
import {
  dismissDevProfile, getDevProfile, listDevProfiles, reviewDevProfile, saveDevProfile, validDevLabel, validDevPort,
} from "./developmentProfiles";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const owner = { generation: "local-example", subscriptionId: "main-subscription" };
const url = location.href;
const cmd = "orchestration_browser_session";
const request = (profile: object) => ({ request: { ...owner, profile } });

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=dev-profiles");
  const state = { generation: owner.generation };
  invoke.mockReset().mockImplementation((name, args) => {
    expect(name).toBe(cmd);
    return devProfileFixture(args, state);
  });
});

afterEach(() => { window.history.replaceState({}, "", url); });

it("accepts only development labels and unambiguous loopback ports", async () => {
  for (const label of ["Staging-1", "Atlas 一", "本机开发", "文".repeat(32)]) expect(validDevLabel(label)).toBe(true);
  for (const label of ["", " x", "x ", "x  y", "  ", "-", "x.y", "x\u2066", "ghp_synthetic", "AIza_example",
    "a".repeat(41), "文".repeat(33), "x\u0000", "http://dev"]) expect(validDevLabel(label)).toBe(false);
  for (const port of ["1024", "5173", "65535"]) expect(validDevPort(port)).toBe(true);
  for (const port of ["0", "443", "1023", "05173", "65536", "1e4", "3000 ", "1.5", "127.0.0.1:8080"]) {
    await expect(reviewDevProfile(owner, "Demo", port, null)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("lists only matching summaries, binds the original detail and sends no endpoint to duplicate", async () => {
  const page = await listDevProfiles(owner);
  expect(page.items).toHaveLength(10);
  expect(page.more).toBe(true);
  expect(JSON.stringify(page)).not.toContain("127.0.0.1");
  await expect(getDevProfile(owner, page.items[1])).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  const detail = await getDevProfile(owner, page.items[0]);
  await expect(reviewDevProfile(owner, "Other", "5555", detail)).rejects.toThrow();
  const view = await reviewDevProfile(owner, "Copy", "5173", detail);
  expect(invoke).toHaveBeenLastCalledWith(cmd, request({ type: "session.duplicate", operationId: detail.operationId,
    source: detail.source, label: "Copy" }));
  expect(view.original).toEqual(detail);
  expect(view.entry.address).toBe(detail.entry.address);
  await dismissDevProfile(owner, view);
  await expect(dismissDevProfile(owner, view)).rejects.toThrow();
  const last = await listDevProfiles(owner, page.items[9].operationId);
  expect(last.items).toHaveLength(1);
  expect(last.more).toBe(false);
});

it("rejects mixed pagination, hidden metadata and changed generation, owner or source", async () => {
  const page = await listDevProfiles(owner);
  const first = page.items[0];
  for (const change of [{ generation: "other" }, { subscriptionId: "foreign" }, { status: "saved" },
    { after: first.operationId }, { more: 1 }, { items: [] }, { items: [first, first], more: false },
    { items: [...page.items, page.items[9]] }, { items: [...page.items].reverse() },
    { items: [{ ...page.items[1], name: "Dev · Hidden" }], more: false }, { credentials: false },
    { items: [{ ...first, host: "hidden" }], more: false }]) {
    invoke.mockResolvedValueOnce({ ...page, ...change });
    await expect(listDevProfiles(owner)).rejects.toThrow();
  }
  const info = await getDevProfile(owner, first);
  for (const change of [{ source: "" }, { authorizedAtMs: first.authorizedAtMs - 1 }, { sessionId: "foreign" },
    { originalOperationId: first.operationId }, ...[{ address: "https://example.invalid/" }, { name: "Dev · Other" },
      { hasCredentials: true }, { developmentOnly: false }, { protocol: "SSH" }, { port: 1023 },
      { username: "user" }].map((entry) => ({ entry: { ...info.entry, ...entry } }))]) {
    invoke.mockResolvedValueOnce({ ...owner, status: "profile", profile: { ...info, ...change } });
    await expect(getDevProfile(owner, first)).rejects.toThrow();
  }
});

it("requires a separate live confirmation and exactly one matching database receipt", async () => {
  const view = await reviewDevProfile(owner, "Atlas", "5173", null);
  for (const change of [{ expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 180_000 },
    { review: view.operationId }, { subscriptionId: "foreign" }, { generation: "other" }]) {
    await expect(saveDevProfile(owner, { ...view, ...change }, true)).rejects.toThrow();
  }
  await expect(saveDevProfile(owner, view, false)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  const profile = { operationId: view.operationId, authorizedAtMs: Date.now(), action: view.action, source: "e".repeat(64),
    originalOperationId: null, entry: view.entry };
  const receipt = { ...owner, status: "saved", review: view.review, profile, opened: false, overwroteExisting: false };
  for (const change of [{ opened: true }, { overwroteExisting: true }, { review: view.operationId }, { private: true },
    { profile: { ...profile, operationId: view.review } }, { profile: { ...profile, originalOperationId: view.review } },
    { profile: { ...profile, entry: { ...profile.entry, address: "http://127.0.0.1:5173/?key=x" } } }]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...change });
    await expect(saveDevProfile(owner, view, true)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(receipt);
  expect(await saveDevProfile(owner, view, true)).toEqual(profile);
  expect(invoke).toHaveBeenLastCalledWith(cmd, request({ type: "confirm", operationId: view.operationId,
    review: view.review, action: "session.create", confirmed: true, developmentOnly: true }));
});
