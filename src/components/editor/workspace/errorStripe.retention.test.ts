import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createErrorStripe, setErrorStripeSources, type ErrorStripeSources } from "./errorStripe";

function usage(line: number, write = false) {
  const range = { start: { line, character: 0 }, end: { line, character: 6 } };
  return { range, kind: write ? 3 : 2 };
}

function sources(...lines: number[]): ErrorStripeSources {
  return { diagnostics: [], gitChanges: [], usages: lines.map((n) => usage(n)) };
}

const views: EditorView[] = [];

function setup(lines: number) {
  const doc = Array.from({ length: lines }, (_, i) => `Public text row ${i}`).join("\n");
  const state = EditorState.create({ doc, extensions: createErrorStripe() });
  const view = new EditorView({ state, parent: document.body });
  views.push(view);
  const stripe = view.dom.querySelector<HTMLElement>(".cm-error-stripe")!;
  const button = (number: number) =>
    stripe.querySelector<HTMLButtonElement>(`[data-kind="usage"][data-line="${number}"]`)!;
  const show = (next: ErrorStripeSources) => view.dispatch({ effects: setErrorStripeSources.of(next) });
  return { view, stripe, button, show };
}

afterEach(() => {
  for (const view of views.splice(0)) view.destroy();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe("retained workspace error stripe", () => {
  it("keeps the 704 report buttons without DOM writes on an equivalent refresh", () => {
    const { stripe, show, button } = setup(704);
    const rows = Array.from({ length: 704 }, (_, i) => i);
    show(sources(...rows));
    const before = Array.from(stripe.children);
    const observer = new MutationObserver(() => {});
    observer.observe(stripe, { subtree: true, attributes: true, childList: true });
    show(sources(...rows));
    show(sources(...rows));
    const writes = observer.takeRecords();
    observer.disconnect();
    expect(stripe.childElementCount).toBe(704);
    expect(stripe.dataset.markCount).toBe("704");
    expect(button(1).getAttribute("aria-label")).toBe("Line 1: Usage");
    expect(button(704).getAttribute("aria-label")).toBe("Line 704: Usage");
    expect(writes.length).toBe(0);
    expect(before.every((node, i) => node === stripe.children[i])).toBe(true);
  });

  it("remeasures retained marks and keeps labels and click positions current", () => {
    const { view, button, show } = setup(8);
    const geometry = vi.spyOn(view, "contentHeight", "get").mockReturnValue(800);
    show(sources(1));
    const mark = button(2);
    const top = parseFloat(mark.style.top);
    expect(top).toBeGreaterThan(0);
    geometry.mockReturnValue(400);
    view.dispatch({
      changes: { from: 0, insert: "prefix " },
      effects: setErrorStripeSources.of({ ...sources(), usages: [usage(1, true)] }),
    });
    expect(button(2)).toBe(mark);
    expect(mark.getAttribute("aria-label")).toBe("Line 2: Write usage");
    expect(mark.title).toBe("2: Write usage");
    expect(parseFloat(mark.style.top)).toBeCloseTo(top * 2);
    const down = new MouseEvent("mousedown", { cancelable: true, bubbles: true });
    mark.dispatchEvent(down);
    expect(down.defaultPrevented).toBe(true);
    mark.click();
    expect(view.state.selection.main.head).toBe(view.state.doc.line(2).from);
    expect(view.hasFocus).toBe(true);
    expect(view.state.doc.toString()).toMatch(/^prefix Public/);
  });

  it("keeps line and priority order across changes and ignores old detached targets", () => {
    const { view, show, button, stripe } = setup(9);
    show(sources(4, 6));
    const keep = button(5);
    const removed = button(7);
    show({
      ...sources(8, 4, 0, 4),
      diagnostics: [{ range: usage(4).range, severity: 1, message: "error", code: null, source: null }],
    });
    const rows = Array.from(stripe.querySelectorAll("button"), (el) => [el.dataset.line, el.dataset.kind]);
    expect(rows).toEqual([["1", "usage"], ["5", "error"], ["5", "usage"], ["9", "usage"]]);
    expect(button(5)).toBe(keep);
    expect(removed.isConnected).toBe(false);
    removed.click();
    expect(view.state.selection.main.head).toBe(0);
    keep.click();
    expect(view.state.selection.main.head).toBe(view.state.doc.line(5).from);
    show(sources());
    expect(stripe.childElementCount).toBe(0);
    expect(stripe.dataset.markCount).toBe("0");
  });

  it("does not dispatch a stale line during a pending document refresh or after destroy", () => {
    vi.useFakeTimers();
    const { view, button, show, stripe } = setup(6);
    show(sources(0, 5));
    const last = button(6);
    const first = button(1);
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: "one" } });
    const dispatch = vi.spyOn(view, "dispatch");
    last.click();
    expect(dispatch).not.toHaveBeenCalled();
    vi.advanceTimersByTime(160);
    expect(stripe.querySelectorAll("button")).toHaveLength(1);
    expect(button(1)).toBe(first);
    view.destroy();
    dispatch.mockClear();
    first.click();
    expect(dispatch).not.toHaveBeenCalled();
    expect(stripe.isConnected).toBe(false);
  });
});
