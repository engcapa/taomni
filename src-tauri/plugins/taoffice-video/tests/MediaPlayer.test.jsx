import React from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";
import { openMediaResource } from "../frontend/mediaResource.js";

vi.mock("../frontend/mediaResource.js", async (original) => ({
  ...await original(),
  openMediaResource: vi.fn(),
}));

let MediaPlayer;
beforeAll(async () => {
  globalThis.__taomniHost = { React, i18n: { useLocale: () => ({ locale: "en" }) } };
  ({ default: MediaPlayer } = await import("../frontend/index.js"));
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

function loadMetadata(player) {
  Object.defineProperties(player, {
    readyState: { value: 4, configurable: true },
    duration: { value: 8, configurable: true },
    videoWidth: { value: 160, configurable: true },
  });
  fireEvent.loadedMetadata(player);
}

it("keeps one playback surface beside the export controls through visibility and compatibility changes", async () => {
  const close = vi.fn();
  vi.mocked(openMediaResource).mockImplementation(async (_source, _mime, attempt) => ({
    url: "blob:" + attempt, close,
  }));
  const source = { name: "sample.mkv", extension: "mkv", saveCopy: vi.fn(), copyExtensions: ["webm"] };
  const view = render(<MediaPlayer document={source} active />);
  const player = await screen.findByTestId("taoffice-media-player");
  expect(player).toHaveAttribute("data-playback", "compatible");
  loadMetadata(player);
  expect(screen.getByTestId("taoffice-media-export-open")).toBeVisible();

  const pause = vi.fn();
  Object.defineProperties(player, { paused: { value: false }, pause: { value: pause } });
  view.rerender(<MediaPlayer document={source} active={false} />);
  expect(pause).toHaveBeenCalledOnce();
  view.rerender(<MediaPlayer document={source} active />);
  expect(screen.getAllByTestId("taoffice-media-player")).toEqual([player]);

  fireEvent.change(screen.getByTestId("taoffice-media-playback-mode"), { target: { value: "stream" } });
  const direct = await screen.findByTestId("taoffice-media-player");
  expect(direct).toHaveAttribute("data-playback", "stream");
  loadMetadata(direct);
  expect(screen.getAllByTestId("taoffice-media-player")).toEqual([direct]);
  expect(player).not.toBeInTheDocument();
  expect(close).toHaveBeenCalledOnce();
  expect(screen.getByTestId("taoffice-media-export-open")).toBeVisible();
});

it("records the actual seek and decoder failure across replacement without accepting events from the old player", async () => {
  const close = vi.fn();
  vi.mocked(openMediaResource).mockImplementation(async (_source, _mime, attempt) => ({
    url: "blob:" + attempt, close,
  }));
  const source = { name: "sample.webm", extension: "webm" };
  render(<MediaPlayer document={source} active />);
  const player = await screen.findByTestId("taoffice-media-player");
  loadMetadata(player);
  fireEvent.keyDown(player, { key: "ArrowRight" });
  expect(player.currentTime).toBe(5);
  fireEvent.seeked(player);
  const surface = screen.getByTestId("taoffice-media");
  const trace = () => JSON.parse(surface.dataset.mediaDiagnostics);
  expect(trace()).toEqual(expect.arrayContaining([
    expect.objectContaining({ event: "seek-request", target: 5, mime: "video/webm" }),
    expect.objectContaining({ event: "seeked", currentTime: 5, error: null }),
  ]));
  Object.defineProperty(player, "error", { value: { code: 3, message: "decode rejected" } });
  fireEvent.error(player);
  expect(await screen.findByTestId("taoffice-media-error")).toHaveTextContent("decode rejected");
  expect(trace()).toEqual(expect.arrayContaining([
    expect.objectContaining({ event: "error", error: { code: 3, message: "decode rejected" } }),
    expect.objectContaining({ event: "source-closed" }),
  ]));
  const count = trace().length;
  fireEvent.seeked(player);
  expect(trace()).toHaveLength(count);
});

it("opens one scoped stream when proactive WKWebView preparation exceeds the read budget", async () => {
  vi.stubGlobal("navigator", { userAgent: "Macintosh AppleWebKit/605.1.15" });
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  const close = vi.fn();
  vi.mocked(openMediaResource).mockReset().mockImplementation(async (_source, _mime, attempt) => {
    if (attempt === "native") throw new Error("too_large: Document exceeds 32 MiB");
    return { url: "http://127.0.0.1/media/scoped", close };
  });
  const source = { name: "large.webm", extension: "webm" };
  const view = render(<MediaPlayer document={source} active api={{ invoke: vi.fn() }} />);
  const player = await screen.findByTestId("taoffice-media-player");
  expect(player).toHaveAttribute("data-playback", "stream");
  loadMetadata(player);
  expect(player).toHaveAttribute("data-ready", "true");
  expect(openMediaResource.mock.calls.map((call) => call[2])).toEqual(["native", "stream"]);
  expect(screen.queryByTestId("taoffice-media-error")).not.toBeInTheDocument();
  view.unmount();
  expect(close).toHaveBeenCalledOnce();
});
