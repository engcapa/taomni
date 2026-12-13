import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { LiveWindow } from "./LiveWindow";

afterEach(() => vi.restoreAllMocks());

it("keeps the same live DOM and unsaved input when the native child closes", () => {
  const frame = document.createElement("iframe");
  document.body.appendChild(frame);
  const popup = frame.contentWindow!;
  vi.spyOn(window, "open").mockReturnValue(popup);
  vi.spyOn(popup, "close").mockImplementation(() => {});
  render(<LiveWindow title="Draft">{() => <textarea aria-label="draft" />}</LiveWindow>);
  const draft = screen.getByLabelText("draft");
  fireEvent.change(draft, { target: { value: "unsaved" } });
  fireEvent.click(screen.getByTestId("live-window-detach"));
  expect(popup.document.querySelector("textarea")).toBe(draft);
  expect(popup.document.querySelector("button")).toBeInstanceOf(frame.contentWindow!.document.createElement("button").constructor);
  fireEvent.change(draft, { target: { value: "updated" } });
  fireEvent(popup, new Event("pagehide"));
  expect(screen.getByLabelText("draft")).toBe(draft);
  expect(draft).toHaveValue("updated");
  frame.remove();
});
