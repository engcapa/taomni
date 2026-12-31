import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Workbench from "./Workbench";

class Socket {
  static OPEN = 1;
  static latest: Socket;
  readyState = 1;
  bufferedAmount = 0;
  url: string;
  send = vi.fn();
  close = vi.fn();
  onopen = () => {};
  onmessage = (_event: { data: unknown }) => {};
  onclose = () => {};

  constructor(url: string) {
    this.url = url;
    Socket.latest = this;
  }

  deliver(data: unknown) {
    act(() => this.onmessage({ data }));
  }
}

function pair() {
  const input = screen.getByTestId("cef-qa-code");
  const token = "ab".repeat(32);
  fireEvent.change(input, { target: { value: "45001." + token } });
  fireEvent.submit(input.closest("form")!);
  const socket = Socket.latest;
  expect(input).toHaveValue("");
  expect(socket.url).toBe("ws://127.0.0.1:45001/");
  act(() => socket.onopen());
  expect(socket.send).toHaveBeenCalledOnce();
  expect(socket.send).toHaveBeenCalledWith(token);
  socket.deliver("ready");
  socket.deliver("state 1 2 1 0");
  return socket;
}

beforeEach(() => {
  vi.stubGlobal("WebSocket", Socket);
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    clearRect: vi.fn(), putImageData: vi.fn(),
  } as unknown as CanvasRenderingContext2D);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("paired QA workspace", () => {
  it("keeps untrusted addresses local and commits navigation only after a CEF event", () => {
    render(<Workbench active leave={vi.fn()} />);
    const socket = pair();
    const address = screen.getByTestId("cef-qa-address");
    expect(address).toHaveValue("taomni.qa/notes");
    socket.send.mockClear();
    fireEvent.change(address, { target: { value: "https://example.invalid" } });
    fireEvent.keyDown(address, { key: "Enter" });
    expect(address).toHaveAttribute("aria-invalid", "true");
    expect(socket.send).not.toHaveBeenCalled();
    fireEvent.change(address, { target: { value: "reading" } });
    fireEvent.keyDown(address, { key: "Enter", keyCode: 229 });
    expect(socket.send).not.toHaveBeenCalled();
    fireEvent.keyDown(address, { key: "Enter" });
    expect(socket.send).toHaveBeenCalledOnce();
    expect(address).toHaveValue("taomni.qa/notes");
    socket.deliver("state 1 2 2 1");
    expect(address).toHaveValue("taomni.qa/reading");
    fireEvent.click(screen.getByTestId("cef-qa-add"));
    expect(screen.getAllByRole("tab")).toHaveLength(2);
    fireEvent.click(screen.getByTestId("cef-qa-close"));
    expect(address).toHaveValue("taomni.qa/reading");
    expect(screen.getAllByRole("tab")).toHaveLength(1);
  });

  it("commits Chinese input once, blocks stale sessions and disconnects on unmount", () => {
    const { unmount } = render(<Workbench active leave={vi.fn()} />);
    const old = pair();
    const surface = screen.getByTestId("cef-qa-surface");
    old.send.mockClear();
    fireEvent.compositionStart(surface);
    fireEvent.keyDown(surface, { key: "Enter", keyCode: 229 });
    fireEvent.input(surface, { data: "中", inputType: "insertCompositionText" });
    expect(old.send).not.toHaveBeenCalled();
    fireEvent.compositionEnd(surface, { data: "中" });
    expect(old.send).toHaveBeenCalledOnce();
    expect(new DataView(old.send.mock.calls[0][0]).getUint16(6, true)).toBe(0x4e2d);
    act(() => old.onclose());
    expect(screen.getByRole("alert")).toBeVisible();
    const current = pair();
    old.deliver("state 1 2 2 1");
    expect(screen.getByTestId("cef-qa-address")).toHaveValue("taomni.qa/notes");
    unmount();
    expect(current.send).toHaveBeenLastCalledWith("close");
    expect(current.close).toHaveBeenCalledOnce();
  });

  it("exposes the private surface only after storage isolation and keeps the old tab intact", () => {
    render(<Workbench active leave={vi.fn()} />);
    const socket = pair();
    socket.deliver("state 1 2 2 1");
    fireEvent.click(screen.getByTestId("cef-qa-private"));
    expect(screen.queryByTestId("cef-qa-surface")).toBeNull();
    expect(screen.getAllByRole("tab")[1]).toHaveAttribute("data-storage", "pending");
    socket.deliver("isolated 2");
    socket.deliver("state 2 3 1 0");
    expect(screen.getAllByRole("tab")[1]).toHaveAttribute("data-storage", "private");
    expect(screen.getByTestId("cef-qa-address")).toHaveValue("taomni.qa/notes");
    fireEvent.click(screen.getByTestId("cef-qa-close"));
    expect(screen.getByRole("tab")).toHaveAttribute("data-storage", "default");
    expect(screen.getByTestId("cef-qa-address")).toHaveValue("taomni.qa/reading");
  });
});
