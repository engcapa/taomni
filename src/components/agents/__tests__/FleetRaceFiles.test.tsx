import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { FleetRaceFiles } from "../FleetRaceFiles";

const files = [{ path: "doc.md", before: null, after: "<img src='unused'>" }];
const toggle = () => screen.getByTestId("fleet-race-files-toggle");
const shown = () => screen.queryByTestId("fleet-race-files");
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("shows inert plain text and closes exactly at one minute without a second read", async () => {
  vi.useFakeTimers();
  const inspect = vi.fn(async () => files);
  render(<FleetRaceFiles current={() => true} inspect={inspect} />);
  await act(async () => { fireEvent.click(toggle()); });
  expect(shown()).toHaveTextContent("<img src='unused'>");
  expect(shown()?.querySelector("img")).toBeNull();
  act(() => vi.advanceTimersByTime(59_999));
  expect(shown()).not.toBeNull();
  act(() => vi.advanceTimersByTime(1));
  expect(shown()).toBeNull();
  expect(toggle()).toHaveAttribute("aria-expanded", "false");
  expect(inspect).toHaveBeenCalledTimes(1);
});

it("keeps an expired read separate from a new explicit request", async () => {
  vi.useFakeTimers();
  let done!: (rows: typeof files) => void;
  const inspect = vi.fn(() => new Promise<typeof files>((resolve) => { done = resolve; }));
  render(<FleetRaceFiles current={() => true} inspect={inspect} />);
  fireEvent.click(toggle());
  const late = done;
  act(() => vi.advanceTimersByTime(15_000));
  expect(screen.getByRole("alert")).toBeInTheDocument();
  expect(inspect).toHaveBeenCalledTimes(1);
  fireEvent.click(toggle());
  await act(async () => late(files));
  expect(shown()).toBeNull();
  expect(toggle()).toBeDisabled();
  await act(async () => done(files));
  expect(shown()).not.toBeNull();
  expect(inspect).toHaveBeenCalledTimes(2);
});
