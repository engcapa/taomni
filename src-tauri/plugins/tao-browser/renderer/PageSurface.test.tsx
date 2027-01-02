import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { PageSurface, pixels, sameOwner, type PagePort } from "./PageSurface";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const owner = { hostInstance: "host", generation: "1", windowInstance: "window",
  surfaceId: "surface", identityId: "a", routeRevision: 1 };

it("requires all binding fields and a complete bounded BGRA frame", () => {
  for (const key of Object.keys(owner)) expect(sameOwner(owner, { ...owner, [key]: "" })).toBe(false);
  expect([...pixels(1, 1, Uint8Array.of(3, 4, 5, 0))]).toEqual([5, 4, 3, 255]);
  expect(() => pixels(1, 2, new Uint8Array(4))).toThrow();
  expect(() => pixels(4097, 1, new Uint8Array(4097 * 4))).toThrow();
});

it("drops foreign frames, acknowledges hidden frames, revokes gaps and commits IME once", () => {
  const clearRect = vi.fn();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ clearRect } as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 400, 300));
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  let receive!: Parameters<PagePort["subscribe"]>[0];
  const unsubscribe = vi.fn();
  const port: PagePort = {
    owner, send: vi.fn(), visible: vi.fn(), command: vi.fn(), acknowledge: vi.fn(),
    close: vi.fn().mockResolvedValue(true), navigate: vi.fn(),
    subscribe: (callback) => { receive = callback; return unsubscribe; },
  };
  const view = render(<PageSurface active port={port} t={(en) => en} />);
  const field = screen.getByLabelText("Page input");
  fireEvent.compositionStart(field);
  fireEvent.compositionEnd(field, { data: "汉" });
  fireEvent.input(field, { data: "汉", inputType: "insertText" });
  expect(port.send).toHaveBeenCalledExactlyOnceWith({ kind: "ime", text: "汉", commit: true });
  view.rerender(<PageSurface active={false} port={port} t={(en) => en} />);
  const paint = { kind: "paint" as const, sequence: 1, frame: 2, owner, width: 1, height: 1, bgra: new Uint8Array(4) };
  act(() => receive({ ...paint, owner: { ...owner, windowInstance: "other" } }));
  expect(port.acknowledge).not.toHaveBeenCalled();
  act(() => receive(paint));
  expect(port.acknowledge).toHaveBeenCalledWith(2);
  const surface = field.closest("section")!;
  expect(surface.dataset.documentSequence).toBe("0");
  act(() => receive({ kind: "navigation", owner, sequence: 2, outcome: "network" }));
  expect(surface.dataset.documentSequence).toBe("0");
  act(() => receive({ kind: "navigation", owner, sequence: 3, outcome: null }));
  expect(surface.dataset.documentSequence).toBe("1");
  act(() => receive({ ...paint, sequence: 5 }));
  expect(port.close).toHaveBeenCalledWith(true);
  expect(clearRect).toHaveBeenCalled();
  expect(unsubscribe).toHaveBeenCalledOnce();
});

it("shows a hand over links and clears the input cursor on navigation or tab changes", () => {
  const clearRect = vi.fn();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ clearRect } as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 400, 300));
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  let receive!: Parameters<PagePort["subscribe"]>[0];
  const unsubscribe = vi.fn();
  const port: PagePort = {
    owner, send: vi.fn(), visible: vi.fn(), command: vi.fn(), acknowledge: vi.fn(),
    close: vi.fn().mockResolvedValue(true), navigate: vi.fn(),
    subscribe: (callback) => { receive = callback; return unsubscribe; },
  };
  const view = render(<PageSurface active port={port} t={(en) => en} />);
  const field = screen.getByLabelText("Page input");
  act(() => receive({ kind: "cursor", shape: "pointer", sequence: 1, owner }));
  expect(field.style.cursor).toBe("pointer");
  act(() => receive({ kind: "status", sequence: 2, owner,
    status: { loading: true, canBack: false, canForward: false, origin: "" } }));
  expect(field.style.cursor).toBe("");
  act(() => receive({ kind: "cursor", shape: "text", sequence: 3, owner }));
  expect(field.style.cursor).toBe("text");
  view.rerender(<PageSurface active={false} port={port} t={(en) => en} />);
  act(() => receive({ kind: "cursor", shape: "pointer", sequence: 4, owner }));
  expect(field.style.cursor).toBe("");
});
