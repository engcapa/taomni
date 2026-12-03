import * as React from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";

let SlideNavigation;
let observer;
beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ SlideNavigation } = await import("./SlideNavigation.jsx"));
  vi.unstubAllGlobals();
});
beforeEach(() => {
  vi.stubGlobal("IntersectionObserver", class {
    observe = vi.fn();
    disconnect = vi.fn();
    constructor(callback) { this.notify = callback; observer = this; }
  });
  HTMLElement.prototype.scrollIntoView = vi.fn();
});
afterEach(() => {
  cleanup();
  delete HTMLElement.prototype.scrollIntoView;
  vi.unstubAllGlobals();
});

const names = ["Overview", "Delivery", "Review", "Appendix"];
function Navigation({ active = true, observe = vi.fn(), reorder, sorter }) {
  const [selected, select] = React.useState(0);
  return <SlideNavigation titles={names} selected={selected} thumbnails={new Map([[1, "blob:delivery"]])}
    width={960} height={540} active={active} select={select} observe={observe} label={(_zh, en) => en}
    reorder={reorder} hiddenSlides={sorter?.hidden} sorter={sorter} />;
}

it("keeps one tab stop and moves selection, focus and scroll together", () => {
  render(<Navigation />);
  const rows = screen.getAllByRole("option");
  expect(rows.map(row => row.tabIndex)).toEqual([0, -1, -1, -1]);
  fireEvent.click(rows[1]);
  expect(rows[1]).toHaveAttribute("aria-selected", "true");
  fireEvent.keyDown(rows[1], { key: "End" });
  expect(rows[3]).toHaveFocus();
  fireEvent.keyDown(rows[3], { key: "ArrowUp" });
  expect(rows[2]).toHaveFocus();
  fireEvent.keyDown(rows[2], { key: "Home" });
  expect(rows[0]).toHaveFocus();
  fireEvent.keyDown(rows[0], { key: "PageDown" });
  expect(rows[1]).toHaveFocus();
  fireEvent.keyDown(rows[1], { key: "PageUp" });
  fireEvent.keyDown(rows[0], { key: "r" });
  expect(rows[2]).toHaveFocus();
  expect(rows.map(row => row.tabIndex)).toEqual([-1, -1, 0, -1]);
  expect(rows[2].scrollIntoView).toHaveBeenCalled();
});

it("ignores composing, modified and inactive navigation and requests only visible miniature images", () => {
  const observe = vi.fn();
  const view = render(<Navigation observe={observe} />);
  const rows = screen.getAllByRole("option");
  act(() => observer.notify([{ target: rows[1], isIntersecting: true }, { target: rows[2], isIntersecting: false }]));
  expect(observe).toHaveBeenLastCalledWith([1]);
  const thumbnail = rows[1].querySelector("img");
  expect(thumbnail).toHaveAttribute("src", "blob:delivery");
  expect(thumbnail).toHaveAttribute("data-image-ready", "false");
  fireEvent.load(thumbnail);
  expect(thumbnail).toHaveAttribute("data-image-ready", "true");
  fireEvent.error(thumbnail);
  expect(rows[1].querySelector("img")).toBeNull();
  expect(rows[1]).toHaveTextContent("Delivery");
  for (const event of [{ isComposing: true }, { ctrlKey: true }, { shiftKey: true }]) {
    fireEvent.keyDown(rows[0], { key: "End", ...event });
    expect(rows[0]).toHaveAttribute("aria-selected", "true");
  }
  const current = observer;
  view.rerender(<Navigation active={false} observe={observe} />);
  fireEvent.keyDown(rows[0], { key: "End" });
  expect(rows[0]).toHaveAttribute("aria-selected", "true");
  expect(current.disconnect).toHaveBeenCalled();
  expect(observe).toHaveBeenLastCalledWith([]);
});

it("navigates the sorter grid in two dimensions and activates the focused slide", () => {
  const open = vi.fn();
  render(<Navigation sorter={{ open, hidden: [false, false, false, true] }} />);
  const rows = screen.getAllByRole("option");
  rows.forEach((row, index) => Object.defineProperty(row, "offsetTop", { value: index < 2 ? 0 : 175 }));
  expect(screen.getByRole("listbox", { name: "Slide Sorter" })).toBeVisible();
  expect(rows[3]).toHaveAccessibleName("Slide 4 · Appendix · Hidden");

  fireEvent.keyDown(rows[0], { key: "ArrowRight" });
  expect(rows[1]).toHaveFocus();
  fireEvent.keyDown(rows[1], { key: "ArrowDown" });
  expect(rows[3]).toHaveFocus();
  expect(rows[3]).toHaveAttribute("aria-selected", "true");
  fireEvent.keyDown(rows[3], { key: "ArrowDown" });
  fireEvent.keyDown(rows[3], { key: "Enter", isComposing: true });
  expect(rows[3]).toHaveFocus();
  expect(open).not.toHaveBeenCalled();
  fireEvent.keyDown(rows[3], { key: "Enter" });
  fireEvent.doubleClick(rows[0]);
  expect(open.mock.calls).toEqual([[3], [0]]);
});

it("renders sorter slides as selectable in read-only documents and exposes reordering only when available", () => {
  const open = vi.fn();
  const view = render(<Navigation sorter={{ open }} />);
  const rows = screen.getAllByRole("option");
  expect(rows.every((row) => !row.draggable)).toBe(true);
  fireEvent.click(rows[1]);
  expect(rows[1]).toHaveAttribute("aria-selected", "true");
  expect(open).not.toHaveBeenCalled();
  view.rerender(<Navigation sorter={{ open }} reorder={vi.fn()} />);
  expect(rows.every((row) => row.draggable)).toBe(true);
  view.rerender(<Navigation sorter={{ open }} reorder={vi.fn()} active={false} />);
  expect(rows.every((row) => !row.draggable)).toBe(true);
});
