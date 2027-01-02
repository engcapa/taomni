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

it.each(["Enter", "Escape"])("restores native focus without forwarding a dialog's %s release", (key) => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ clearRect: vi.fn() } as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 400, 300));
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  let receive!: Parameters<PagePort["subscribe"]>[0];
  const input = vi.fn();
  const preedit = vi.fn();
  const port: PagePort = {
    owner, send: input, preedit, visible: vi.fn(), command: vi.fn(), acknowledge: vi.fn(), dialog: vi.fn(),
    close: vi.fn().mockResolvedValue(true), navigate: vi.fn(),
    subscribe: (callback) => { receive = callback; return vi.fn(); },
  };
  render(<PageSurface active port={port} t={(en) => en} />);
  const field = screen.getByTestId("bv2-page-input");
  field.focus();
  const dialog = { code: 3 as const, request: 1, document: 1, origin: "https://one.test", message: "", initial: "" };
  act(() => receive({ kind: "dialog", owner, sequence: 1, dialog }));
  const prompt = screen.getByTestId("bv2-web-dialog-text");
  expect(prompt).toHaveFocus();
  const chord = { key, code: key, keyCode: key === "Enter" ? 13 : 27 };
  fireEvent.keyDown(prompt, chord);
  expect(port.dialog).toHaveBeenCalledWith(dialog, expect.objectContaining({ accept: key === "Enter" }));
  act(() => receive({ kind: "dialog", owner, sequence: 2 }));
  expect(field).toHaveFocus();
  fireEvent.keyUp(field, chord);
  expect(input.mock.calls.map(([event]) => event)).toEqual([
    { kind: "focus", focused: true },
    { kind: "focus", focused: false },
    { kind: "focus", focused: true },
  ]);
  expect(preedit.mock.calls).toEqual([[field], [null], [field]]);
  fireEvent.keyDown(field, chord);
  fireEvent.keyUp(field, chord);
  expect(input.mock.calls.slice(3).map(([event]) => event)).toEqual([
    { kind: "key", down: true, code: key, keyCode: chord.keyCode, modifiers: 0 },
    { kind: "key", down: false, code: key, keyCode: chord.keyCode, modifiers: 0 },
  ]);
  expect(port.close).not.toHaveBeenCalled();
});

it("requires all binding fields and a complete bounded BGRA frame", () => {
  for (const key of Object.keys(owner)) expect(sameOwner(owner, { ...owner, [key]: "" })).toBe(false);
  expect([...pixels(1, 1, Uint8Array.of(3, 4, 5, 0))]).toEqual([5, 4, 3, 255]);
  expect(() => pixels(1, 2, new Uint8Array(4))).toThrow();
  expect(() => pixels(4097, 1, new Uint8Array(4097 * 4))).toThrow();
});

it("refuses a synthetic commit-only pair, a stale end and a second end after a completed composition", () => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ clearRect: vi.fn() } as unknown as CanvasRenderingContext2D);
  vi.spyOn(HTMLCanvasElement.prototype, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 400, 300));
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  const send = vi.fn();
  const preedit = vi.fn();
  const port: PagePort = {
    owner, send, preedit, visible: vi.fn(), command: vi.fn(), acknowledge: vi.fn(),
    close: vi.fn().mockResolvedValue(true), navigate: vi.fn(), subscribe: () => vi.fn(),
  };
  const view = render(<PageSurface active port={port} t={(en) => en} />);
  const field = screen.getByTestId("bv2-page-input");
  field.focus();
  fireEvent.input(field, { target: { value: "你好" }, data: "你好", inputType: "insertFromComposition", isComposing: true });
  fireEvent.compositionEnd(field, { data: "你好" });
  fireEvent.compositionStart(field);
  field.blur();
  field.focus();
  fireEvent.compositionEnd(field, { data: "过期" });
  fireEvent.compositionStart(field);
  fireEvent.compositionEnd(field, { data: "好" });
  fireEvent.compositionEnd(field, { data: "好" });
  expect(send.mock.calls.filter(([event]) => event.kind === "ime")).toEqual([
    [{ kind: "ime", text: "好", commit: true }],
  ]);
  view.unmount();
  expect(preedit.mock.calls).toEqual([[field], [null], [field], [null]]);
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
