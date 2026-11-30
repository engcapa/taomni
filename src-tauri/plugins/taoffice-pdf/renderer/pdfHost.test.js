import { describe, expect, it, vi } from "vitest";
import { openPdfHost, pdfHostActions } from "./pdfHost.js";

describe("PDF host adapter", () => {
  it("keeps stable page IDs and sends only changes since the acknowledged save", () => {
    const baseline = {
      layout: [{ number: 2, rotation: 90 }, { number: 1, rotation: 0 }, { number: 3, rotation: 0 }],
      values: new Map([["Approved", true]]),
      markup: new Map([[2, [{ kind: "note", points: [[10, 20]], text: "Earlier note" }]]]),
    };
    const newNote = { kind: "note", points: [[15, 22]], text: "New note" };
    const draft = {
      layout: [{ number: 3, rotation: 0 }, { number: 2, rotation: 180 }],
      values: new Map([["Approved", false]]),
      markup: new Map([[2, [...baseline.markup.get(2), newNote]]]),
    };
    const fields = [{ name: "Approved", type: "checkbox", value: "Off", exportValues: "Yes" }];
    expect(pdfHostActions(baseline, draft, fields)).toEqual([
      { type: "field", name: "Approved", value: { type: "check", value: false } },
      { type: "annotate", pageId: 2, ...newNote },
      { type: "rotate", pageId: 2, degrees: 90 },
      { type: "removePages", pageIds: [1] },
      { type: "move", pageId: 3, index: 0 },
    ]);
  });

  it("reuses an unacknowledged candidate for a retry and undoes it before staging a newer revision", async () => {
    const methods = [];
    let revision = 0;
    const close = vi.fn();
    const api = {
      deferCleanup: vi.fn(() => close),
      invoke: vi.fn(async (command, input) => {
        methods.push(command);
        if (command === "pdf/open") return { revision };
        if (command === "pdf/apply" || command === "pdf/history") {
          expect(input.revision).toBe(revision);
          return { revision: ++revision };
        }
        if (command === "pdf/snapshot") return { size: 4 };
        if (command === "pdf/readChunk") return { data: "JVBERg==" };
      }),
    };
    const host = await openPdfHost(api, { original: new Uint8Array([1]), name: "Example.pdf" });
    const actions = [{ type: "rotate", pageId: 1, degrees: 90 }];
    const first = await host.snapshot(actions, 1);
    expect(new TextDecoder().decode(first)).toBe("%PDF");
    expect(await host.snapshot(actions, 1)).toBe(first);
    await host.snapshot(actions, 2);
    await host.markSaved();
    await host.snapshot(actions, 3);
    host.close();
    expect(methods).toEqual([
      "pdf/begin", "pdf/append", "pdf/open", "pdf/apply", "pdf/snapshot", "pdf/readChunk",
      "pdf/history", "pdf/apply", "pdf/snapshot", "pdf/readChunk", "pdf/markSaved",
      "pdf/apply", "pdf/snapshot", "pdf/readChunk",
    ]);
    expect(close).toHaveBeenCalledOnce();
  });
});
