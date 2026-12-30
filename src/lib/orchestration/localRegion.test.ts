import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { captureRegion, listScreens, readRegion, validRegion } from "./localRegion";
import { ocrFixture } from "../../stubs/commands/orchestrationOcr";
import { localCapabilities } from "./localPlan";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const original = window.location.href;
const area = { x: 50, y: 10, width: 64, height: 24 };

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", "/?fleetFixture=personal-ocr");
  const state = { generation: "g" };
  invoke.mockReset().mockImplementation(async (_, args) => ocrFixture(args, state));
});
afterEach(() => {
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", original);
});

async function open() {
  const owner = { generation: "g", context: crypto.randomUUID() };
  const controller = new AbortController();
  const info = await listScreens(owner, "subscription", controller.signal);
  const screen = info.displays[0];
  return { owner, controller, info, screen, signal: controller.signal };
}

it("requires the signed local reader and independent region setting in the main window", () => {
  const settings = { maxConcurrentSlots: 1, activeSlots: 0, personalOcr: true, personalRegion: true };
  const name = "capture.screenshot";
  expect(localCapabilities([], "main", settings)).toContain(name);
  expect(localCapabilities([name], "other", settings)).not.toContain(name);
  expect(localCapabilities([name], "main", { ...settings, personalOcr: false })).not.toContain(name);
  expect(localCapabilities([name], "main", { ...settings, personalRegion: false })).not.toContain(name);
});

it("does not allow changed owners, unreviewed displays, fractional or oversized pixels, or a whole screen", async () => {
  const { owner, info, screen, signal } = await open();
  expect(validRegion(screen, { x: 639, y: 239, width: 1, height: 1 })).toBe(true);
  for (const patch of [{ x: -1 }, { y: 0.1 }, { x: 577 }, { width: 0 }, { y: 217 },
    { x: 0, y: 0, width: 640, height: 240 }, { x: NaN }, { other: true }]) {
    await expect(captureRegion(owner, info, screen.display, { ...area, ...patch }, signal)).rejects.toThrow();
  }
  const large = { ...screen, width: 4096, height: 4096 };
  expect(validRegion(large, { ...area, width: 2048, height: 512 })).toBe(true);
  expect(validRegion(large, { ...area, width: 2049 })).toBe(false);
  expect(validRegion({ ...screen, step: 2 }, area)).toBe(true);
  expect(validRegion({ ...screen, step: 2 }, { ...area, y: 11 })).toBe(false);
  expect(validRegion(large, { ...area, width: 1024, height: 1025 })).toBe(false);
  await expect(captureRegion(owner, info, crypto.randomUUID(), area, signal)).rejects.toThrow();
  await expect(captureRegion({ ...owner, context: crypto.randomUUID() }, info, screen.display, area, signal)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("rejects extra pixels, stale subscriptions and mirrored or duplicated displays in the inventory", async () => {
  const { owner, info, screen, signal } = await open();
  for (const change of [{ png: "unexpected" }, { displays: [] }, { expiresAtMs: Date.now() - 1 },
    { displays: [screen, { ...screen, left: -640 }] },
    { displays: [screen, { ...screen, display: crypto.randomUUID(), primary: false }] },
    { displays: [{ ...screen, id: 13 }] }, { subscription: "other" }, { context: crypto.randomUUID() }]) {
    invoke.mockResolvedValueOnce({ ...info, ...change });
    await expect(listScreens(owner, info.subscription, signal)).rejects.toThrow();
  }
});

it("checks the exact region, PNG length, digest, authority and one-use approval without ever submitting pixels", async () => {
  const { owner, info, screen, signal } = await open();
  const image = await captureRegion(owner, info, screen.display, area, signal);
  expect(image.region).toEqual(area);
  for (const change of [{ png: image.png.replace("CAIA", "CAIB") }, { region: { ...area, width: 63 } },
    { digest: "0".repeat(64) }, { bytes: 100 }, { png: "secret" }, { display: crypto.randomUUID() },
    { expiresAtMs: image.expiresAtMs + 1 }, { review: crypto.randomUUID() }, { path: "/tmp/private" }]) {
    await expect(readRegion(owner, info, { ...image, ...change }, signal)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(3);
  invoke.mockResolvedValueOnce({ ...image, region: { ...area, x: 30 } });
  await expect(captureRegion(owner, info, screen.display, area, signal)).rejects.toThrow();
  const text = await readRegion(owner, info, image, signal);
  expect(text.lines).toEqual(["Museum hours", "周二至周日开放"]);
  expect(text.omitted).toBe(true);
  await expect(readRegion(owner, info, image, signal)).rejects.toThrow();
  expect(JSON.stringify(invoke.mock.calls)).not.toContain(image.png);
  expect(JSON.stringify(invoke.mock.calls)).not.toContain("Museum");
});

it("checks a receipt's exact digest and drops delayed responses on cancellation", async () => {
  const { owner, info, screen, signal, controller } = await open();
  const image = await captureRegion(owner, info, screen.display, area, signal);
  const receipt = { context: info.context, review: info.review, expiresAtMs: info.expiresAtMs,
    approved: true, digest: image.digest };
  for (const change of [{ approved: false }, { context: "old" }, { review: "other" }, { extra: true },
    { expiresAtMs: image.expiresAtMs + 1 }, { digest: "e".repeat(64) }]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...change });
    await expect(readRegion(owner, info, image, signal)).rejects.toThrow();
  }
  invoke.mockImplementationOnce(async () => { controller.abort(); return receipt; });
  await expect(readRegion(owner, info, image, signal)).rejects.toThrow();
  await expect(captureRegion(owner, info, screen.display, area, signal)).rejects.toThrow();
  expect(invoke.mock.calls.at(-1)?.[1].request.command.type).toBe("recognizeRegion");
});
