import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ApiError } from "./api";

const mock = vi.hoisted(() => ({ request: vi.fn() }));
vi.mock("./api", async original => ({ ...await original<typeof import("./api")>(), request: mock.request }));

import { DesktopView } from "./DesktopView";

const instance = { id: "pc", deviceId: "phone", label: "PC", endpoint: "https://pc.example", token: "t" };

const sampleScreen = (revision = 1) => ({
  mime: "image/png",
  width: 800,
  height: 500,
  screen_width: 1920,
  screen_height: 1200,
  display_id: "display-1",
  display_name: "Built-in",
  displays: [{ id: "display-1", name: "Built-in", width: 1920, height: 1200, primary: true }],
  captured_at: 1700000000 + revision,
  image_b64: btoa(`png-rev-${revision}`),
});


beforeEach(() => { mock.request.mockReset(); });
afterEach(cleanup);

it("blocks screen image behind settings opt-in and displays live screen once enabled", async () => {
  let allowed = false;
  let seq = 0;
  mock.request.mockImplementation(async (_inst, path: string) => {
    if (path.startsWith("/desktop/screen")) {
      if (!allowed) throw new ApiError("screen_capture_disabled");
      return sampleScreen(++seq);
    }
    if (path === "/desktop/windows") {
      return {
        windows: [{
          id: "win:1", title: "Terminal", app_name: "Taomni", pid: 100,
          x: 0, y: 0, width: 800, height: 600, minimized: false, focused: true, kind: "desktop",
        }],
        screen_capture_enabled: allowed,
      };
    }
    throw new Error(`unexpected path: ${path}`);
  });

  render(<DesktopView instance={instance} />);
  expect(await screen.findByTestId("mobile-screen-disabled")).toHaveTextContent("移动服务");
  expect(screen.queryByTestId("mobile-screen-image")).toBeNull();

  allowed = true;
  fireEvent.click(screen.getByTestId("mobile-desktop-refresh"));
  const img = await screen.findByTestId("mobile-screen-image");
  expect(img).toHaveAttribute("src", `data:image/png;base64,${btoa("png-rev-1")}`);
  expect(screen.getByTestId("mobile-screen-meta")).toHaveTextContent("Built-in");
});

const editor = {
  id: "win:1", title: "Editor", app_name: "Code", pid: 10,
  x: 0, y: 0, width: 600, height: 400, minimized: false, focused: false, kind: "desktop",
};
const legacy = {
  ...editor, id: "tauri:mobile-remote-browser", title: "Retired online view", pid: 20,
  focused: true, kind: "tauri_browser",
};

it("removes navigation and requires a deliberate target when an old server focuses its browser", async () => {
  let screenSeq = 0;
  const inputs: { path: string; body: unknown }[] = [];
  mock.request.mockImplementation(async (_inst, path: string, body?: unknown) => {
    if (path.startsWith("/desktop/screen")) return sampleScreen(++screenSeq);
    if (path === "/desktop/windows") {
      return { windows: [legacy, { ...legacy, id: "win:8", kind: "desktop" }, editor], screen_capture_enabled: true };
    }
    if (path === "/desktop/windows/win%3A1/input") {
      inputs.push({ path, body });
      return { ok: true, window_id: editor.id, title: editor.title };
    }
    throw new Error(`unexpected path: ${path}`);
  });

  render(<DesktopView instance={instance} initialScreenEnabled />);
  await screen.findByTestId("mobile-screen-image");
  const select = await screen.findByTestId("mobile-window-select");
  for (const id of ["card", "url", "open", "status", "storage", "error"]) {
    expect(screen.queryByTestId(`mobile-browser-${id}`)).not.toBeInTheDocument();
  }
  expect(screen.queryByText(/Retired online view|服务端浏览器/)).toBeNull();
  expect(select).toHaveValue("");
  expect(screen.getByTestId("mobile-window-send")).toBeDisabled();
  expect(screen.getByTestId("mobile-window-key-f5")).toBeDisabled();
  expect(screen.getAllByTestId("mobile-window-item")).toHaveLength(1);
  fireEvent.change(select, { target: { value: editor.id } });
  fireEvent.change(screen.getByTestId("mobile-window-input"), { target: { value: "search query" } });
  fireEvent.click(screen.getByTestId("mobile-window-send"));
  expect(await screen.findByTestId("mobile-window-result")).toHaveTextContent("已发送文本");
  expect(inputs[0]).toEqual({
    path: "/desktop/windows/win%3A1/input",
    body: { text: "search query", submit: true },
  });
  fireEvent.click(screen.getByTestId("mobile-window-key-f5"));
  expect(await screen.findByTestId("mobile-window-result")).toHaveTextContent("f5");
  expect(inputs[1]).toEqual({
    path: "/desktop/windows/win%3A1/input",
    body: { text: "", key: "f5", submit: false },
  });
  expect(screenSeq).toBeGreaterThanOrEqual(3);
  expect(mock.request.mock.calls.some(([, path]) => path === "/desktop/browser")).toBe(false);
});

it("does not silently retarget a draft after a refresh or a reused window ID", async () => {
  let windows = [editor];
  const requests: string[] = [];
  mock.request.mockImplementation(async (_inst, path: string) => {
    if (path === "/desktop/windows") return { windows, screen_capture_enabled: false };
    if (path.endsWith("/input")) {
      requests.push(path);
      return { ok: true, window_id: "win:999", title: "Wrong window" };
    }
    throw new ApiError("screen_capture_disabled");
  });
  render(<DesktopView instance={instance} />);
  const select = await screen.findByTestId("mobile-window-select");
  expect(select).toHaveValue(editor.id);
  const field = screen.getByTestId("mobile-window-input");
  fireEvent.change(field, { target: { value: "unsent" } });
  windows = [{ ...editor, pid: 99, title: "Replacement" }];
  fireEvent.click(screen.getByTestId("mobile-windows-refresh"));
  await waitFor(() => expect(select).toHaveValue(""));
  expect(field).toHaveValue("unsent");
  expect(screen.getByTestId("mobile-window-send")).toBeDisabled();
  expect(requests).toEqual([]);
  fireEvent.click(screen.getByTestId("mobile-window-item"));
  fireEvent.click(screen.getByTestId("mobile-window-send"));
  await screen.findByTestId("mobile-window-error");
  expect(screen.queryByTestId("mobile-window-result")).toBeNull();
  expect(field).toHaveValue("unsent");
  expect(requests).toEqual(["/desktop/windows/win%3A1/input"]);
  windows = [legacy];
  fireEvent.click(screen.getByTestId("mobile-windows-refresh"));
  await screen.findByTestId("mobile-windows-empty");
  expect(screen.getByTestId("mobile-window-key-enter")).toBeDisabled();
  windows = [{ ...editor, id: "win:wrapper", focused: true }];
  fireEvent.click(screen.getByTestId("mobile-windows-refresh"));
  expect(await screen.findByTestId("mobile-window-select")).toHaveValue("");
  expect(field).toHaveValue("unsent");
});

it("keeps edits made in flight and ignores a completed input from a previous paired device", async () => {
  let complete: (value: unknown) => void = () => {};
  let sent: AbortSignal | undefined;
  let captures = 0;
  mock.request.mockImplementation(async (current, path: string, _payload, signal: AbortSignal) => {
    if (path.startsWith("/desktop/screen")) {
      if (current.id === instance.id) captures++;
      return sampleScreen();
    }
    if (path === "/desktop/windows") return { windows: [editor], screen_capture_enabled: true };
    if (path === "/desktop/windows/win%3A1/input") {
      sent = signal;
      return new Promise(resolve => { complete = resolve; });
    }
    throw new Error("Unexpected request");
  });
  const view = render(<DesktopView instance={instance} />);
  const field = screen.getByTestId("mobile-window-input");
  const send = screen.getByTestId("mobile-window-send");
  await waitFor(() => expect(send).toBeEnabled());
  fireEvent.change(field, { target: { value: "original" } });
  fireEvent.click(send);
  expect(send).toBeDisabled();
  expect(screen.getByTestId("mobile-window-select")).toBeDisabled();
  fireEvent.change(field, { target: { value: "next edit" } });
  complete({ ok: true, window_id: editor.id, title: editor.title });
  await waitFor(() => expect(send).toBeEnabled());
  expect(field).toHaveValue("next edit");
  fireEvent.click(send);
  expect(sent?.aborted).toBe(false);
  const before = captures;
  view.rerender(<DesktopView instance={{ ...instance, id: "other", deviceId: "other-client" }} />);
  expect(sent?.aborted).toBe(true);
  complete({ ok: true, window_id: editor.id, title: editor.title });
  await screen.findByTestId("mobile-window-select");
  expect(screen.getByTestId("mobile-window-input")).toHaveValue("");
  expect(screen.queryByTestId("mobile-window-result")).toBeNull();
  expect(captures).toBe(before);
});
