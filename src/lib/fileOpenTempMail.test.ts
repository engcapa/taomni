import { beforeEach, describe, expect, it, vi } from "vitest";
import { openFile } from "./openFile";
import { viewerCreateTemp, viewerReleaseTemp } from "./viewer";

vi.mock("./openFile", () => ({ openFile: vi.fn() }));
vi.mock("./sftp", () => ({ sftpStat: vi.fn(async () => ({ fileType: "file" })) }));
vi.mock("./viewer", () => ({ viewerCreateTemp: vi.fn(), viewerReleaseTemp: vi.fn() }));

const request = { key: "same", source: "mail-attachment" as const, fileName: "report.HTM",
  readOnlyReason: "Mail", download: vi.fn(async () => {}) };
const first = "/controlled/first/report.HTM";
const options = { context: "mail-attachment" };
const denied = new Error("Access denied");
beforeEach(() => {
  vi.resetModules();
  vi.resetAllMocks();
  vi.mocked(viewerCreateTemp).mockResolvedValueOnce({ path: first, token: "1" })
    .mockResolvedValueOnce({ path: "/controlled/retry/report.HTM", token: "2" });
  vi.mocked(viewerReleaseTemp).mockResolvedValue(undefined);
});

describe("Mail HTML registration following a completed download", () => {
  it("releases an unclaimed attachment once after overlapping denials and downloads afresh on retry", async () => {
    const { openTemporaryFile } = await import("./fileOpenTemp");
    vi.mocked(openFile).mockRejectedValue(denied);
    const results = await Promise.allSettled([
      openTemporaryFile(request, options), openTemporaryFile(request, options),
    ]);
    expect(results).toEqual([{ status: "rejected", reason: denied }, { status: "rejected", reason: denied }]);
    expect(request.download).toHaveBeenCalledExactlyOnceWith(first);
    expect(viewerReleaseTemp).toHaveBeenCalledExactlyOnceWith(first);
    vi.mocked(openFile).mockResolvedValueOnce("preview:retry");
    await expect(openTemporaryFile(request, options)).resolves.toBe("preview:retry");
    expect(request.download).toHaveBeenLastCalledWith("/controlled/retry/report.HTM");
    expect(viewerReleaseTemp).toHaveBeenCalledOnce();
  });

  it("does not retire a copy while a concurrent request can still claim it", async () => {
    const { openTemporaryFile } = await import("./fileOpenTemp");
    let finish!: (value: string) => void;
    vi.mocked(openFile).mockRejectedValueOnce(denied)
      .mockReturnValueOnce(new Promise<string>(done => { finish = done; }));
    const a = openTemporaryFile(request, options);
    const b = openTemporaryFile(request, options);
    await expect(a).rejects.toBe(denied);
    expect(viewerReleaseTemp).not.toHaveBeenCalled();
    finish("preview:mail");
    await expect(b).resolves.toBe("preview:mail");
    expect(viewerReleaseTemp).not.toHaveBeenCalled();
    expect(request.download).toHaveBeenCalledOnce();
  });

  it.each(["system", "notepad"] as const)("a prior %s open retains its copy when another preview is refused", async mode => {
    const { openTemporaryFile } = await import("./fileOpenTemp");
    vi.mocked(openFile).mockResolvedValueOnce(mode === "notepad" ? "viewer" : undefined)
      .mockRejectedValueOnce(denied);
    await openTemporaryFile(request, { ...options, mode });
    await expect(openTemporaryFile(request, options)).rejects.toBe(denied);
    expect(viewerReleaseTemp).not.toHaveBeenCalled();
    expect(request.download).toHaveBeenCalledOnce();
  });

  it("leaves a mounted source viewer in charge and preserves a rejection over cleanup errors", async () => {
    const { openTemporaryFile } = await import("./fileOpenTemp");
    const { attachViewerHost } = await import("./openFile/viewerHosts");
    const { documentPathKey } = await import("./openFile/pathIdentity");
    vi.mocked(openFile).mockRejectedValue(denied);
    vi.mocked(viewerReleaseTemp).mockRejectedValueOnce(new Error("already gone"));
    const release = attachViewerHost(documentPathKey(first), vi.fn());
    try {
      await expect(openTemporaryFile(request, options)).rejects.toBe(denied);
      expect(viewerReleaseTemp).not.toHaveBeenCalled();
    } finally {
      release();
    }
    await expect(openTemporaryFile({ ...request, key: "retry" }, options)).rejects.toBe(denied);
    expect(viewerReleaseTemp).toHaveBeenCalledExactlyOnceWith("/controlled/retry/report.HTM");
  });
});
