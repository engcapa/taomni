import React from "react";
import { act, render, waitFor } from "@testing-library/react";
import { afterAll, beforeAll, expect, it, vi } from "vitest";

let Viewer;

class TestMessageChannel {
  port1 = { close: vi.fn() };
  port2 = { postMessage: (data) => this.port1.onmessage({ data }) };
}

beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React, i18n: { useLocale: () => ({ locale: "en" }) } });
  vi.stubGlobal("MessageChannel", TestMessageChannel);
  const { craftViewer } = await import("./CraftViewer.jsx");
  Viewer = craftViewer({ name: "DeckCraft", extension: "pptx" });
});

afterAll(() => vi.unstubAllGlobals());

it("keeps an original's draft after writing a copy and commits the same snapshot when closing", async () => {
  const data = Uint8Array.of(80, 75);
  const release = vi.fn();
  const source = {
    extension: "pptx",
    name: "review.pptx",
    trackDraft: vi.fn(() => release),
    saveCopy: vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce("revised.pptx"),
    saveOriginal: vi.fn(async ({ requestId, revision }) => ({ requestId, revision })),
  };
  const { container, unmount } = render(<Viewer document={source} />);
  const frame = container.querySelector("iframe");
  const phase = () => container.querySelector("[data-testid=taoffice-craft]").dataset.phase;
  const connect = vi.spyOn(frame.contentWindow, "postMessage").mockImplementation(() => {});
  window.dispatchEvent(new MessageEvent("message", {
    source: frame.contentWindow, origin: "null", data: "taoffice-craft-ready",
  }));
  const [, , [port]] = connect.mock.calls[0];
  const receive = (message) => act(async () => { port.postMessage(message); });
  try {
    await receive({ type: "opened" });
    await waitFor(() => expect(phase()).toBe("ready"));
    await receive({ type: "edited" });
    await waitFor(() => expect(source.trackDraft).toHaveBeenCalledTimes(1));
    for (let copy = 1; copy <= 2; copy++) {
      await receive({ type: "saveDocument", name: source.name, bytes: data.buffer, saveAs: true });
      await waitFor(() => expect(source.saveCopy).toHaveBeenCalledTimes(copy));
      await waitFor(() => expect(phase()).toBe("dirty"));
    }
    expect(release).not.toHaveBeenCalled();
    await act(async () => {
      expect(await source.trackDraft.mock.calls[0][0].save()).toBe(true);
    });
    expect(source.saveOriginal).toHaveBeenCalledWith(expect.objectContaining({ bytes: data }));
    expect(release).toHaveBeenCalledTimes(1);
    expect(phase()).toBe("saved");
  } finally {
    unmount();
  }
});
