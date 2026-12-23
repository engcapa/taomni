import { StrictMode } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SESSION_ID, controllerMocks, seedSession, sftpMocks, dir, file } from "./tests/fileToolbarWiring/harness";
import { FileBrowser, type SftpPendingUploadRequest } from "./FileBrowser";
import { useSftpStore } from "../../stores/sftpStore";
import { sftpListRemote } from "../../lib/sftp";

const paths = ["/tmp/one", "/data/two"];
const sessionId = "attached-ssh";
const handled = vi.fn();
beforeEach(() => {
  vi.clearAllMocks();
  seedSession();
  const session = useSftpStore.getState().sessions[SESSION_ID];
  useSftpStore.setState({ sessions: { [sessionId]: { ...session, sessionId } } });
});
afterEach(cleanup);

function browser(remoteDir: SftpPendingUploadRequest["remoteDir"] = null, id = 18) {
  return <StrictMode>
    <FileBrowser sessionId={sessionId} host="example.org" username="test" port={22} authMethod="Password"
      showHeader authData={null} pendingUploadRequest={{ id, paths, remoteDir }}
      onPendingUploadRequestHandled={handled} />
  </StrictMode>;
}
function delayedStat() {
  let resolve!: (entry: ReturnType<typeof file>) => void;
  const promise = new Promise<ReturnType<typeof file>>((done) => { resolve = done; });
  return { promise, resolve };
}
const submit = () => screen.getByTestId("sftp-explorer-upload");
const navigate = (path: string) => act(() => useSftpStore.getState().navigate(sessionId, "remote", path));

it("stages mixed paths without accessing or uploading them until the user confirms the browsed directory", async () => {
  sftpMocks.sftpStat.mockResolvedValueOnce(dir("one", { path: paths[0] }));
  render(browser());
  await navigate("/chosen");
  expect(screen.getByTestId("sftp-explorer-destination")).toHaveTextContent("/chosen");
  expect(screen.getAllByRole("checkbox", { checked: true })).toHaveLength(2);
  expect(sftpMocks.sftpStat).not.toHaveBeenCalled();
  expect(controllerMocks.upload).not.toHaveBeenCalled();
  expect(handled).not.toHaveBeenCalled();
  fireEvent.click(submit());
  fireEvent.click(submit());
  await waitFor(() => expect(handled).toHaveBeenCalledExactlyOnceWith(18));
  expect(controllerMocks.upload.mock.calls).toEqual([
    [expect.objectContaining({ path: paths[0], fileType: "dir" }), "/chosen"],
    [expect.objectContaining({ path: paths[1], fileType: "file" }), "/chosen"],
  ]);
});

it("keeps checkbox choices across a panel rotation and only submits the checked paths", async () => {
  render(browser());
  fireEvent.click(screen.getAllByTestId("sftp-explorer-item")[0]);
  fireEvent.click(screen.getByTestId("sftp-orientation-toggle"));
  fireEvent.click(screen.getAllByTestId("sftp-explorer-item")[1]);
  expect(submit()).toBeDisabled();
  fireEvent.click(screen.getAllByTestId("sftp-explorer-item")[1]);
  fireEvent.click(submit());
  await waitFor(() => expect(handled).toHaveBeenCalledOnce());
  expect(controllerMocks.upload).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ path: paths[1] }), "/work");
});

it("cancels while validating without starting a transfer or consuming the next batch", async () => {
  const delayed = delayedStat();
  sftpMocks.sftpStat.mockReturnValueOnce(delayed.promise);
  const view = render(browser());
  fireEvent.click(submit());
  fireEvent.click(screen.getByTestId("sftp-explorer-cancel"));
  view.rerender(browser(null, 19));
  await act(async () => delayed.resolve(file("one", { path: paths[0] })));
  expect(controllerMocks.upload).not.toHaveBeenCalled();
  expect(handled).toHaveBeenCalledExactlyOnceWith(18);
  expect(submit()).toBeEnabled();
});

it("requires a new confirmation if the remote directory changes during validation", async () => {
  const delayed = delayedStat();
  sftpMocks.sftpStat.mockReturnValueOnce(delayed.promise);
  render(browser());
  fireEvent.click(submit());
  await navigate("/different");
  await act(async () => delayed.resolve(file("one", { path: paths[0] })));
  expect(screen.getByRole("alert")).toHaveTextContent("Destination changed");
  expect(controllerMocks.upload).not.toHaveBeenCalled();
  expect(submit()).toBeEnabled();
});

it("blocks failed listings and allows retry after a missing local file is restored", async () => {
  vi.mocked(sftpListRemote).mockRejectedValueOnce(new Error("permission denied"));
  render(browser());
  await navigate("/private");
  expect(submit()).toBeDisabled();
  await navigate("/ok");
  sftpMocks.sftpStat.mockResolvedValueOnce(file("one", { path: paths[0] })).mockRejectedValueOnce(new Error("missing"));
  fireEvent.click(submit());
  await waitFor(() => expect(screen.getByRole("alert")).toHaveTextContent("missing"));
  expect(controllerMocks.upload).not.toHaveBeenCalled();
  fireEvent.click(submit());
  await waitFor(() => expect(handled).toHaveBeenCalledOnce());
  expect(controllerMocks.upload).toHaveBeenCalledTimes(2);
});

it("uploads both folders once to explicitly chosen SFTP home even when the sidebar is elsewhere", async () => {
  for (const path of paths) sftpMocks.sftpStat.mockResolvedValueOnce(dir(path.split("/").at(-1)!, { path }));
  render(browser({ kind: "home" }));
  await waitFor(() => expect(handled).toHaveBeenCalledExactlyOnceWith(18));
  expect(controllerMocks.upload.mock.calls).toEqual(paths.map((path) => [
    expect.objectContaining({ path, fileType: "dir" }), "/home/test",
  ]));
});

it("never falls back to the old directory when the terminal shortcut cannot be listed", async () => {
  vi.mocked(sftpListRemote).mockRejectedValueOnce(new Error("missing"));
  render(browser({ kind: "terminal", cwd: "/gone" }));
  await waitFor(() => expect(handled).toHaveBeenCalledExactlyOnceWith(18));
  expect(controllerMocks.upload).not.toHaveBeenCalled();
});
