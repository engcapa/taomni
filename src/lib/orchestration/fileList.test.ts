import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { checkedDirectoryListing, readDirectory } from "./fileList";

const send = vi.hoisted(() => vi.fn());
vi.mock("./ipc", () => ({ orchestrationRequest: send }));

const request = { runId: "run-1", taskId: "task-1", dispatchId: "dispatch-1", path: "." };
const page = {
  ...request, action: "fs.list", offset: 0, nextOffset: 32, review: "f".repeat(64),
  entries: Array.from({ length: 32 }, (_, i) => ({
    name: "project-" + String(i).padStart(2, "0"), kind: "directory",
  })),
};

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  send.mockReset();
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function reply(fields: Record<string, unknown>) {
  send.mockImplementationOnce(async (_command: string, _params: unknown, requestId: string) => ({
    ok: true, requestId, result: page, ...fields,
  }));
}

it("rejects a success carrying an error, extra continuation or invalid sequence before using its page", async () => {
  for (const extra of [
    { error: { code: "SCOPE_DENIED", retryable: false, messageKey: "orch.error.scopeDenied" } },
    { next: "second" }, { seq: "01" }, { seq: "18446744073709551616" }, { ok: 1 },
  ]) {
    reply(extra);
    expect(await readDirectory(request)).toBeNull();
  }
  expect(send).toHaveBeenCalledTimes(5);
});

it("accepts the inner page continuation on both current and older single-result replies", async () => {
  for (const fields of [{ seq: "0" }, { seq: "18446744073709551615" }, {}]) {
    reply(fields);
    expect(await readDirectory(request)).toEqual(page);
  }
});

it("declines to request names when the WebView lacks WebCrypto", async () => {
  const uuid = crypto.randomUUID.bind(crypto);
  for (const missing of [{ randomUUID: uuid }, { subtle: crypto.subtle }, undefined]) {
    vi.stubGlobal("crypto", missing);
    reply({});
    expect(await readDirectory(request)).toBeNull();
  }
  expect(send).not.toHaveBeenCalled();
});

it("rejects the page if WebCrypto stops during a read", async () => {
  reply({ seq: "10" });
  const result = await readDirectory(request);
  expect(result).toEqual(page);
  vi.spyOn(crypto.subtle, "digest").mockRejectedValueOnce(new Error("unavailable"));
  await expect(checkedDirectoryListing(undefined, result!, false)).rejects.toThrow();
});
