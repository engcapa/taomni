import * as React from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";

let PdfRibbon;
beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ PdfRibbon } = await import("./PdfRibbon.jsx"));
  vi.unstubAllGlobals();
});
afterEach(cleanup);

function Ribbon({ ready }) {
  const [tab, setTab] = React.useState("home");
  const [expanded, setExpanded] = React.useState(true);
  return <PdfRibbon ready={ready} label={(_zh, en) => en} tab={tab} expanded={expanded}
    activate={(target) => { setTab(target); setExpanded(true); }} toggle={() => setExpanded(!expanded)}>
    {(mode) => <button type="button">{mode} command</button>}
  </PdfRibbon>;
}

it("moves keyboard focus through active ribbons and reopens a collapsed tab", () => {
  const { rerender } = render(<Ribbon ready={false} />);
  const home = screen.getByRole("tab", { name: "Home" });
  const page = screen.getByRole("tab", { name: "Page" });
  const protect = screen.getByRole("tab", { name: "Protect" });
  expect(page).toBeDisabled();
  home.focus();
  fireEvent.keyDown(home, { key: "End" });
  expect(home).toHaveFocus();
  rerender(<Ribbon ready />);
  fireEvent.keyDown(home, { key: "End", isComposing: true });
  expect(home).toHaveFocus();
  fireEvent.keyDown(home, { key: "End" });
  expect(protect).toHaveFocus();
  expect(document.getElementById(protect.getAttribute("aria-controls"))).toBe(screen.getByRole("tabpanel"));
  expect(screen.getByRole("button", { name: "protect command" })).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Collapse ribbon" }));
  expect(protect).toHaveAttribute("aria-selected", "true");
  expect(screen.queryByRole("tabpanel")).toBeNull();
  fireEvent.click(protect);
  expect(screen.getByRole("button", { name: "protect command" })).toBeVisible();
});
