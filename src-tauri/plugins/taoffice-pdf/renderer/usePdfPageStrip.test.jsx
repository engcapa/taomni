import * as React from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, expect, it, vi } from "vitest";
import { PDF_PAGE_INSET } from "./pdfPageStrip.js";

let usePdfPageStrip;
let resizeListeners = [];
let OriginalResizeObserver;

beforeAll(async () => {
  OriginalResizeObserver = globalThis.ResizeObserver;
  globalThis.ResizeObserver = class {
    constructor(callback) {
      this.callback = callback;
      resizeListeners.push(callback);
    }
    observe() {}
    disconnect() {
      resizeListeners = resizeListeners.filter((entry) => entry !== this.callback);
    }
  };
  vi.stubGlobal("__taomniHost", { React });
  ({ usePdfPageStrip } = await import("./usePdfPageStrip.js"));
  vi.unstubAllGlobals();
});

afterAll(() => {
  globalThis.ResizeObserver = OriginalResizeObserver;
});

afterEach(() => {
  cleanup();
  resizeListeners = [];
  vi.restoreAllMocks();
});

function createViewportMetrics(initialWidth, initialHeight) {
  let scrollTopValue = 0;
  let clientWidthValue = initialWidth;
  let clientHeightValue = initialHeight;
  let attached = null;
  function attach(node) {
    if (!node || attached === node) return;
    attached = node;
    Object.defineProperties(node, {
      clientWidth: { configurable: true, get: () => clientWidthValue },
      clientHeight: { configurable: true, get: () => clientHeightValue },
      scrollTop: {
        configurable: true,
        get: () => scrollTopValue,
        set: (value) => { scrollTopValue = value; },
      },
    });
  }
  return {
    attach,
    node: () => attached,
    setSize(nextWidth, nextHeight) {
      clientWidthValue = nextWidth;
      clientHeightValue = nextHeight;
    },
    setScrollTop(value) {
      scrollTopValue = value;
    },
  };
}

function Harness({ pdf, layout, page, jump, onPage, metrics }) {
  const viewport = React.useRef(null);
  const strip = usePdfPageStrip({ pdf, layout, viewport, page, jump, zoom: 1, rotation: 0, active: true, onPage });
  return <div data-testid="strip" data-height={strip.height} onScroll={strip.onScroll} ref={(node) => {
    metrics.attach(node);
    viewport.current = node;
  }} />;
}

it("keeps a short last page active when viewport height grows before ResizeObserver commits", async () => {
  const pageModels = new Map([
    [1, { getViewport: () => ({ width: 349.5, height: 489 }) }],
    [2, { getViewport: () => ({ width: 540, height: 390 }) }],
  ]);
  const pdf = { getPage: (number) => Promise.resolve(pageModels.get(number)) };
  const layout = [{ number: 1, rotation: 0 }, { number: 2, rotation: 0 }];
  const metrics = createViewportMetrics(800, 520);
  const onPage = vi.fn();

  const { rerender } = render(<Harness pdf={pdf} layout={layout} page={1} jump={0} onPage={onPage} metrics={metrics} />);
  await act(async () => { await Promise.resolve(); await Promise.resolve(); });

  rerender(<Harness pdf={pdf} layout={layout} page={2} jump={1} onPage={onPage} metrics={metrics} />);
  await act(async () => { await Promise.resolve(); await Promise.resolve(); });

  const stripElement = screen.getByTestId("strip");
  const pageTwoTop = 16 + 489 + 24 - PDF_PAGE_INSET;
  expect(stripElement.scrollTop).toBe(pageTwoTop);

  // Simulate ribbon shrinking: viewport grows before React commits the taller trailing space,
  // clamping scrollTop downward and firing a scroll event before ResizeObserver runs.
  metrics.setSize(800, 600);
  metrics.setScrollTop(pageTwoTop - 70);
  fireEvent.scroll(stripElement);
  expect(onPage).not.toHaveBeenCalled();

  await act(async () => {
    for (const listener of [...resizeListeners]) listener();
  });
  expect(stripElement.scrollTop).toBe(pageTwoTop);
  expect(onPage).not.toHaveBeenCalled();

  // Genuine upward scroll when dimensions match still updates the active page.
  metrics.setScrollTop(0);
  fireEvent.scroll(stripElement);
  expect(onPage).toHaveBeenCalledWith(1);
});
