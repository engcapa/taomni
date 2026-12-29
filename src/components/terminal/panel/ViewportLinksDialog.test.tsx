import type { Terminal } from "@xterm/xterm";
import { afterEach, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { getLocale, setLocale } from "../../../lib/i18n";
import { ViewportLinksDialog } from "./ViewportLinksDialog";
import { parseViewportTargets } from "./viewportTargetParser";

const mocks = vi.hoisted(() => ({
  kinds: vi.fn(), native: vi.fn(() => false), stat: vi.fn(), file: vi.fn(), explorer: vi.fn(), write: vi.fn(), web: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", async (load) => ({
  ...await load<typeof import("@tauri-apps/api/core")>(), invoke: mocks.kinds,
}));
vi.mock("../../../lib/runtime", async (load) => ({
  ...await load<typeof import("../../../lib/runtime")>(), isTauriRuntime: mocks.native,
}));
vi.mock("../../../lib/sftp", async (load) => ({
  ...await load<typeof import("../../../lib/sftp")>(), sftpStat: mocks.stat, effectiveFileType: (entry: { fileType?: string }) => entry.fileType ?? "file",
}));
vi.mock("../../../lib/openFile", () => ({ openFile: mocks.file }));
vi.mock("../../../lib/explorer/openExplorer", () => ({ openExplorer: mocks.explorer }));
vi.mock("../../../lib/clipboard", () => ({ writeText: mocks.write }));
vi.mock("../../../lib/webLinks/openWebLink", async (load) => ({
  ...await load<typeof import("../../../lib/webLinks/openWebLink")>(), openWebLink: mocks.web,
}));

afterEach(() => { cleanup(); vi.resetAllMocks(); });

function show(id = "a", reveal?: () => Promise<void>) {
  const close = vi.fn();
  const links = parseViewportTargets(["./src/a.ts:1:8", "./src/b.ts", "https://example.org/(q)"],
    { cwd: "/work", remote: !!reveal, platform: "linux" });
  const snapshot = { id, links, cwd: "/work", terminal: { element: document.body } as Terminal, workspaceId: "original", reveal };
  const view = render(<ViewportLinksDialog key={id} snapshot={snapshot} close={close} />);
  return { ...view, close, search: screen.getByTestId("terminal-links-search") };
}

it("classifies a local snapshot once, excluding network paths, URLs and unmapped targets", async () => {
  mocks.native.mockReturnValue(true);
  mocks.kinds.mockResolvedValue(["directory", "file", null]);
  const links = parseViewportTargets(["C:/work/docs.txt", "./plain", "C:/work/.env", "//host/share/f.txt",
    "/home/user/blocked", "https://example.org"], { cwd: "C:\\work", platform: "windows", remote: false });
  const close = vi.fn();
  render(<ViewportLinksDialog snapshot={{ id: "win", terminal: {} as Terminal, cwd: "C:\\work", links }} close={close} />);
  await waitFor(() => expect(screen.getByTitle("C:\\work\\docs.txt")).toHaveAttribute("data-kind", "directory"));
  expect(screen.getByTitle("C:\\work\\plain")).toHaveAttribute("data-kind", "file");
  expect(screen.getByTitle("C:\\work\\.env")).toHaveAttribute("data-kind", "path");
  fireEvent.click(screen.getByTestId("terminal-links-filter-directory"));
  expect(screen.getAllByRole("row")).toHaveLength(1);
  expect(mocks.kinds).toHaveBeenCalledExactlyOnceWith("terminal_local_path_kinds", {
    paths: ["C:\\work\\docs.txt", "C:\\work\\plain", "C:\\work\\.env"],
  });
  mocks.stat.mockResolvedValue({ fileType: "dir" });
  fireEvent.click(screen.getByTestId("terminal-links-open"));
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
  expect(mocks.stat).toHaveBeenCalledExactlyOnceWith("", "C:\\work\\docs.txt", "local");
  expect(mocks.explorer).toHaveBeenCalledExactlyOnceWith("C:\\work\\docs.txt", { forceNew: false });
  expect(mocks.file).not.toHaveBeenCalled();
});

it("keeps late metadata out of a new remote snapshot and never sends remote targets to local IPC", async () => {
  mocks.native.mockReturnValue(true);
  let finish!: (kinds: string[]) => void;
  mocks.kinds.mockReturnValueOnce(new Promise<string[]>((resolve) => { finish = resolve; }));
  show().unmount();
  show("remote", vi.fn());
  await act(async () => finish(["file", "directory"]));
  expect(screen.getByTitle("/work/src/b.ts")).toHaveAttribute("data-kind", "path");
  expect(mocks.kinds).toHaveBeenCalledOnce();
});

it("filters without probing, keeps keyboard search focus and copies only visible targets", async () => {
  const { search, close } = show();
  expect(search).toHaveFocus();
  fireEvent.change(search, { target: { value: "SRC" } });
  fireEvent.keyDown(search, { key: "ArrowDown" });
  expect(search).toHaveFocus();
  expect(screen.getAllByRole("row")[1]).toHaveAttribute("aria-selected", "true");
  fireEvent.click(screen.getByTestId("terminal-links-copy-all"));
  expect(mocks.write).toHaveBeenCalledWith("/work/src/a.ts:1:8\n/work/src/b.ts");
  await waitFor(() => expect(screen.getByTestId("terminal-links-copy-all")).toBeEnabled());
  fireEvent.keyDown(search, { key: "Enter", isComposing: true });
  fireEvent.keyDown(search, { key: "Escape" });
  expect(search).toHaveValue("");
  expect(mocks.stat).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
  fireEvent.keyDown(search, { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
});

it("retains a failed row, repeats stat and dispatches the original location once", async () => {
  const { search, close } = show();
  mocks.stat.mockRejectedValueOnce(new Error("ENOENT")).mockResolvedValue({});
  fireEvent.change(search, { target: { value: "a.ts" } });
  fireEvent.keyDown(search, { key: "Enter" });
  fireEvent.keyDown(search, { key: "Enter" });
  await screen.findByRole("alert");
  expect(search).toHaveValue("a.ts");
  expect(mocks.file).not.toHaveBeenCalled();
  fireEvent.click(screen.getByTestId("terminal-links-retry"));
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
  expect(mocks.stat).toHaveBeenCalledTimes(2);
  expect(mocks.file).toHaveBeenCalledWith("/work/src/a.ts", {
    context: "terminal-link", mode: "taomni", workspaceId: "original", line: 1,
    location: { kind: "text", line: 1, column: 8 },
  });
});

it("drops a late stat after close and never probes a remote path locally", async () => {
  let finish!: () => void;
  mocks.stat.mockReturnValue(new Promise<void>((resolve) => { finish = resolve; }));
  const a = show();
  fireEvent.keyDown(a.search, { key: "Enter" });
  a.unmount();
  const reveal = vi.fn().mockRejectedValue(new Error("disconnected"));
  const b = show("b", reveal);
  await act(async () => finish());
  expect(b.search).toHaveFocus();
  expect(mocks.file).not.toHaveBeenCalled();
  fireEvent.keyDown(b.search, { key: "Enter" });
  await screen.findByRole("alert");
  expect(reveal).toHaveBeenCalledWith("/work/src/a.ts", "/work", expect.any(AbortSignal));
  expect(b.close).not.toHaveBeenCalled();
  expect(mocks.stat).toHaveBeenCalledOnce();
});

it("routes through link preferences and keeps a rejected URL open for retry", async () => {
  const { search, close } = show();
  mocks.web.mockResolvedValue({ ok: false });
  fireEvent.change(search, { target: { value: "example" } });
  fireEvent.keyDown(search, { key: "Enter" });
  await screen.findByRole("alert");
  expect(mocks.web).toHaveBeenCalledWith({ href: "https://example.org/(q)", source: "terminal", target: "default",
    signal: expect.any(AbortSignal), isValid: expect.any(Function),
  });
  expect(close).not.toHaveBeenCalled();
});

it.each([
  ["Browser module options…", "internal"],
  ["Open in system browser", "system"],
])("keeps the explicit %s target across failure and retry", async (name, target) => {
  const { search, close } = show();
  mocks.web.mockResolvedValueOnce({ ok: false, error: "token=hidden" }).mockResolvedValueOnce({ ok: true });
  fireEvent.change(search, { target: { value: "example" } });
  fireEvent.click(screen.getByTestId("terminal-links-more"));
  fireEvent.click(await screen.findByText(name));
  expect(await screen.findByRole("alert")).not.toHaveTextContent("token=hidden");
  expect(close).not.toHaveBeenCalled();
  fireEvent.click(screen.getByTestId("terminal-links-retry"));
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
  const request = {
    source: "terminal", href: "https://example.org/(q)", target,
    signal: expect.any(AbortSignal), isValid: expect.any(Function),
  };
  expect(mocks.web.mock.calls).toEqual([[request], [request]]);
  expect(mocks.stat).not.toHaveBeenCalled();
});

it("returns from the keyboard menu to the original row and copies its source location", async () => {
  const { close } = show();
  const row = screen.getAllByRole("row")[0];
  act(() => row.focus());
  fireEvent.keyDown(row, { key: "F10", shiftKey: true });
  const action = await screen.findByText("Show full address");
  fireEvent.keyDown(action, { key: "Escape" });
  await waitFor(() => expect(screen.queryByText("Show full address")).toBeNull());
  expect(row).toHaveFocus();
  expect(close).not.toHaveBeenCalled();
  fireEvent.keyDown(row, { key: "c", ctrlKey: true });
  await screen.findByText("Copied 1");
  expect(mocks.write).toHaveBeenCalledExactlyOnceWith("/work/src/a.ts:1:8");
  expect(mocks.stat).not.toHaveBeenCalled();
});

it("does not dispatch a local stat or open for an unmapped Linux path", async () => {
  const links = parseViewportTargets(["/home/person/notes.txt"], { cwd: null, remote: false, platform: "windows" });
  const close = vi.fn();
  render(<ViewportLinksDialog snapshot={{ id: "win", links, cwd: null, terminal: {} as Terminal }} close={close} />);
  expect(screen.getByTestId("terminal-links-open")).toBeDisabled();
  fireEvent.keyDown(screen.getByTestId("terminal-links-search"), { key: "Enter" });
  await waitFor(() => expect(screen.getByTestId("terminal-links-copy")).toBeEnabled());
  fireEvent.click(screen.getByTestId("terminal-links-copy"));
  await screen.findByText("Copied 1");
  expect(mocks.write).toHaveBeenCalledWith("/home/person/notes.txt");
  expect(mocks.stat).not.toHaveBeenCalled();
  expect(mocks.file).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
});

it("ties the module choice to the visible snapshot and cancels its pending intent on unmount", async () => {
  const { search, unmount, close } = show();
  let finish!: (value: { ok: boolean }) => void;
  mocks.web.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  fireEvent.change(search, { target: { value: "example" } });
  fireEvent.click(screen.getByTestId("terminal-links-more"));
  const choice = await screen.findByTestId("context-menu-item-web-open-internal");
  expect(choice).toHaveTextContent("Browser module options…");
  expect(screen.getByTestId("context-menu-item-web-open-system")).toHaveTextContent("Open in system browser");
  expect(screen.queryByText("Open in built-in browser")).not.toBeInTheDocument();
  fireEvent.click(choice);
  await waitFor(() => expect(mocks.web).toHaveBeenCalledOnce());
  const operation = mocks.web.mock.calls[0][0];
  expect(operation.isValid()).toBe(true);
  expect(operation.signal.aborted).toBe(false);
  unmount();
  expect(operation.signal.aborted).toBe(true);
  await act(async () => { finish({ ok: true }); });
  expect(close).not.toHaveBeenCalled();
});

it("keeps module and system choices distinct in Chinese without dispatching on IME Return", async () => {
  const prior = getLocale();
  setLocale("zh-CN");
  const { search, unmount } = show();
  try {
    fireEvent.change(search, { target: { value: "example" } });
    fireEvent.keyDown(search, { key: "Enter", isComposing: true });
    expect(mocks.web).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("terminal-links-more"));
    expect(await screen.findByTestId("context-menu-item-web-open-internal")).toHaveTextContent("浏览器模块选项…");
    expect(screen.getByTestId("context-menu-item-web-open-system")).toHaveTextContent("使用系统浏览器打开");
    expect(screen.queryByText("在内置浏览器打开")).not.toBeInTheDocument();
  } finally {
    unmount();
    setLocale(prior);
  }
});
