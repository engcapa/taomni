import { afterEach, beforeEach, expect, it, vi } from "vitest";

const readSystemFont = vi.hoisted(() => vi.fn<(family: string) => Promise<ArrayBuffer>>());
vi.mock("../ipc/application", () => ({ readSystemFont }));

beforeEach(() => {
  vi.resetModules();
  readSystemFont.mockReset();
});

afterEach(() => vi.useRealTimers());

it("coalesces concurrent reads and keeps cached bytes available for each editor to transfer", async () => {
  const { readDocumentSystemFont } = await import("./documentSystemFont");
  readSystemFont.mockResolvedValue(Uint8Array.of(1, 2, 3).buffer);

  const [first, second] = await Promise.all([
    readDocumentSystemFont("Noto Sans CJK SC"),
    readDocumentSystemFont("Noto Sans CJK SC"),
  ]);
  structuredClone(first, { transfer: [first] });

  expect(first.byteLength).toBe(0);
  expect(new Uint8Array(second)).toEqual(Uint8Array.of(1, 2, 3));
  expect(new Uint8Array(await readDocumentSystemFont("Noto Sans CJK SC"))).toEqual(Uint8Array.of(1, 2, 3));
  expect(readSystemFont).toHaveBeenCalledOnce();
});

it("retries missing fonts and refreshes cached fonts after the expiry", async () => {
  const { readDocumentSystemFont } = await import("./documentSystemFont");
  vi.useFakeTimers();
  readSystemFont.mockRejectedValueOnce(new Error("The font is not installed"))
    .mockResolvedValueOnce(Uint8Array.of(1).buffer).mockResolvedValueOnce(Uint8Array.of(2).buffer);

  await expect(readDocumentSystemFont("Release CJK")).rejects.toThrow("not installed");
  expect(new Uint8Array(await readDocumentSystemFont("Release CJK"))).toEqual(Uint8Array.of(1));
  vi.advanceTimersByTime(5 * 60 * 1000);
  expect(new Uint8Array(await readDocumentSystemFont("Release CJK"))).toEqual(Uint8Array.of(2));
  expect(readSystemFont).toHaveBeenCalledTimes(3);
});

it("evicts the least recently used fonts when the byte budget is full", async () => {
  const { readDocumentSystemFont } = await import("./documentSystemFont");
  const font = new ArrayBuffer(16 * 1024 * 1024);
  readSystemFont.mockResolvedValue(font);

  await readDocumentSystemFont("First");
  await readDocumentSystemFont("Second");
  await readDocumentSystemFont("First");
  await readDocumentSystemFont("Third");
  await readDocumentSystemFont("First");
  await readDocumentSystemFont("Second");

  expect(readSystemFont.mock.calls.map(([family]) => family)).toEqual(["First", "Second", "Third", "Second"]);
});
