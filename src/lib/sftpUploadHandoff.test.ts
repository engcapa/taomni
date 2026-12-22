// @vitest-environment node
import { expect, it, vi } from "vitest";
import { HANDOFF_TTL_MS } from "./detachedSession";
import { offerSftpUpload, receiveSftpUpload } from "./sftpUploadHandoff";

it("isolates two popup batches and refuses to replay one after a reload", async () => {
  const first = offerSftpUpload(["/one"], vi.fn());
  const second = offerSftpUpload(["/two", "/three"], vi.fn());
  const firstReceive = vi.fn();
  const secondReceive = vi.fn();
  const close = [first.close, second.close, receiveSftpUpload(first.name, firstReceive)];
  try {
    await vi.waitFor(() => expect(firstReceive).toHaveBeenCalledExactlyOnceWith(["/one"]));
    const reload = vi.fn();
    close.push(receiveSftpUpload(first.name, reload), receiveSftpUpload(second.name, secondReceive));
    await vi.waitFor(() => expect(secondReceive).toHaveBeenCalledExactlyOnceWith(["/two", "/three"]));
    expect(reload).not.toHaveBeenCalled();
  } finally {
    close.forEach((dispose) => dispose());
  }
});

it("reports a missing receiver but releases a blocked popup without a second warning", () => {
  vi.useFakeTimers();
  try {
    const blocked = vi.fn();
    const expired = vi.fn();
    offerSftpUpload(["/blocked"], blocked).close();
    offerSftpUpload(["/expired"], expired);
    vi.advanceTimersByTime(HANDOFF_TTL_MS * 2);
    expect(expired).toHaveBeenCalledOnce();
    expect(blocked).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});
