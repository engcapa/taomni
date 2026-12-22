import { StrictMode } from "react";
import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { SESSION_ID, controllerMocks, seedSession, sftpMocks } from "./tests/fileToolbarWiring/harness";
import { FileBrowser } from "./FileBrowser";
import { useSftpStore } from "../../stores/sftpStore";

afterEach(cleanup);

it("uploads both Explorer folders once to remote home when remounting an attached sidebar", async () => {
  seedSession();
  const sessionId = "attached-ssh";
  const session = useSftpStore.getState().sessions[SESSION_ID];
  useSftpStore.setState({ sessions: { [sessionId]: { ...session, sessionId } } });
  const paths = ["/tmp/one", "/tmp/two"];
  for (const path of paths) {
    sftpMocks.sftpStat.mockResolvedValueOnce({
      name: path.slice(5), path, fileType: "dir", size: 0, mode: 0o755, mtime: 0, isHidden: false,
    });
  }
  const handled = vi.fn();
  render(<StrictMode>
    <FileBrowser sessionId={sessionId} host="example.org" username="test" port={22} authMethod="Password"
      authData={null} pendingUploadRequest={{ id: 18, paths, remoteDir: null }}
      onPendingUploadRequestHandled={handled} />
  </StrictMode>);
  await waitFor(() => expect(handled).toHaveBeenCalledExactlyOnceWith(18));
  expect(controllerMocks.upload.mock.calls).toEqual(paths.map((path) => [
    expect.objectContaining({ path, fileType: "dir" }), "/home/test",
  ]));
});
