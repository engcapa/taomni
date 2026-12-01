import * as React from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";

let SlideViewport;
let observer;
const size = { width: 1280, height: 720 };

beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ SlideViewport } = await import("./SlideViewport.jsx"));
  vi.unstubAllGlobals();
});

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", class {
    constructor(callback) {
      observer = callback;
    }
    observe() {}
    disconnect() {}
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function measure(width, height) {
  act(() => observer([{ contentRect: { width, height } }]));
}

it("recalculates the fitted image and editing coordinates from the space reclaimed by notes", () => {
  const onFitChange = vi.fn();
  render(<SlideViewport size={size} zoom={null} description="Slide 1" onFitChange={onFitChange}>
    {(extent) => <span data-testid="object-coordinates">{extent.width} × {extent.height}</span>}
  </SlideViewport>);

  measure(1000, 432);
  expect(onFitChange).toHaveBeenLastCalledWith(60);
  expect(screen.getByTestId("taoffice-ppt-slide-page")).toHaveStyle({ width: "768px", height: "432px" });
  expect(screen.getByTestId("object-coordinates")).toHaveTextContent("768 × 432");

  measure(1000, 468);
  expect(onFitChange).toHaveBeenLastCalledWith(65);
  expect(screen.getByTestId("taoffice-ppt-slide-page")).toHaveStyle({ width: "832px", height: "468px" });
  expect(screen.getByTestId("object-coordinates")).toHaveTextContent("832 × 468");
});

it("keeps the inspected point centered when notes resize a fixed-zoom view", () => {
  render(<SlideViewport size={size} zoom={150} description="Slide 1">
    {() => <span>Canvas</span>}
  </SlideViewport>);
  const viewport = screen.getByTestId("taoffice-ppt-slide-viewport");
  const page = screen.getByTestId("taoffice-ppt-slide-page");
  Object.defineProperties(page, { offsetWidth: { value: 1920 }, offsetHeight: { value: 1080 } });
  let height = 432;
  Object.defineProperties(viewport, { clientWidth: { value: 900 }, clientHeight: { get: () => height } });

  measure(900, height);
  viewport.scrollTop = 364;
  fireEvent.scroll(viewport);
  height = 472;
  measure(900, height);

  expect(viewport).toHaveAttribute("data-zoom", "150");
  expect(viewport.scrollTop).toBeCloseTo(344);
  expect(page).toHaveStyle({ width: "1920px", height: "1080px" });
});
