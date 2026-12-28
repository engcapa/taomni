import { beforeEach, describe, expect, it, vi } from "vitest";
import { localHtmlExitIpc } from "./localHtmlExit";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ listen: mocks.listen }) }));

beforeEach(() => { vi.resetAllMocks(); });

describe("offline exit IPC", () => {
  it("never lets a renderer submit a phase, document list or target window", async () => {
    await localHtmlExitIpc.review("operation");
    await localHtmlExitIpc.claim("instance", "notice");
    await localHtmlExitIpc.answer("instance", "notice", false);
    await localHtmlExitIpc.release("operation");
    expect(mocks.invoke.mock.calls).toEqual([
      ["viewer_local_html", { request: { op: "reviewExit", operationId: "operation" } }],
      ["viewer_local_html", { request: { op: "claimExit", instance: "instance", notice: "notice" } }],
      ["viewer_local_html", { request: { op: "answerExit", instance: "instance", notice: "notice", accepted: false } }],
      ["viewer_local_html", { request: { op: "releaseExit", operationId: "operation" } }],
    ]);
  });

  it("filters event data and stops both window listeners", async () => {
    const request = vi.fn();
    const abort = vi.fn();
    const stop1 = vi.fn();
    const stop2 = vi.fn();
    mocks.listen.mockResolvedValueOnce(stop1).mockResolvedValueOnce(stop2);
    const stop = await localHtmlExitIpc.listen(request, abort);
    const [[abortName, sendAbort], [requestName, send]] = mocks.listen.mock.calls;
    expect([abortName, requestName]).toEqual(["viewer-local-html-exit-abort", "viewer-local-html-exit"]);
    for (const payload of [null, "exit-id", "", { round: "commit" }, "a".repeat(33), "G".repeat(32)]) {
      send({ payload });
    }
    sendAbort({ payload: null });
    sendAbort({ payload: "" });
    expect(request).not.toHaveBeenCalled();
    expect(abort).not.toHaveBeenCalled();
    send({ payload: "a".repeat(32) });
    sendAbort({ payload: "exit-1" });
    expect(request).toHaveBeenCalledExactlyOnceWith("a".repeat(32));
    expect(abort).toHaveBeenCalledExactlyOnceWith("exit-1");
    stop();
    expect(stop1).toHaveBeenCalledOnce();
    expect(stop2).toHaveBeenCalledOnce();
  });

  it("cleans up partial listener registration before refusing a review", async () => {
    const stop = vi.fn();
    mocks.listen.mockResolvedValueOnce(stop).mockRejectedValueOnce(new Error("window gone"));
    await expect(localHtmlExitIpc.listen(vi.fn(), vi.fn())).rejects.toThrow("window gone");
    expect(stop).toHaveBeenCalledOnce();
  });
});
