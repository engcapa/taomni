import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { IdentityRules } from "./BrowserIdentityRouting";
import keyboard from "../../../src-tauri/src/qa_driver_keyboard.js?raw";

vi.mock("../../stores/browserStore", () => ({
  useBrowserStore: (select: (state: object) => unknown) => select({
    identityDirectory: {
      defaultId: "local",
      identities: [{ id: "local", name: "Default", state: "active" }],
      rules: [],
    },
    identityBinding: { context: { kind: "regular", identityId: "local" } },
  }),
}));

afterEach(cleanup);

it("keeps the actual route label in its native disclosure and opens the editable pattern", () => {
  render(<IdentityRules />);
  const details = screen.getByTestId("browser-route-rules") as HTMLDetailsElement;
  const label = screen.getByTestId("browser-route-rules-label");
  expect(label.parentElement?.tagName).toBe("SUMMARY");
  expect(label.parentElement?.parentElement).toBe(details);
  expect(label).toHaveTextContent(/link routing rules/i);
  expect(details.open).toBe(false);
  fireEvent.click(label);
  expect(details.open).toBe(true);
  expect(screen.getByTestId("browser-route-pattern")).toBeVisible();
  fireEvent.click(label);
  expect(details.open).toBe(false);
});

/** Exercise the very same constructed-key entry as the isolated WKWebView
 * bridge. This is a shell default-action test, not a physical keyboard test. */
function originalDisclosure() {
  render(<dialog open role="dialog" aria-modal="true" data-testid="browser-identity-dialog"><IdentityRules /></dialog>);
  const details = screen.getByTestId("browser-route-rules") as HTMLDetailsElement;
  const summary = screen.getByTestId("browser-route-rules-label").parentElement!;
  const dialog = screen.getByTestId("browser-identity-dialog") as HTMLDialogElement;
  const issue = new Function(keyboard + "\nconst activate = createQaButtonKeyboard(); return (type, key, event, mods) => dispatchQaKeyToFocus(type, key, event, mods, activate);")() as
    (type: string, key: string, event: KeyboardEvent, mods: Record<string, boolean>) => void;
  const key = (type: "keydown" | "keyup", value: string, options: KeyboardEventInit = {}) =>
    issue(type, value, new KeyboardEvent(type, { key: value, bubbles: true, cancelable: true, ...options }),
      { Meta: !!options.metaKey, Control: !!options.ctrlKey, Alt: !!options.altKey, Shift: !!options.shiftKey });
  return { details, summary, dialog, key };
}

it("activates the original disclosure once per Enter or Space gesture and keeps the original summary focused", () => {
  const { details, summary, key } = originalDisclosure();
  fireEvent.click(screen.getByTestId("browser-route-rules-label"));
  const clicks = vi.fn();
  summary.addEventListener("click", clicks);
  summary.focus();
  expect(summary).toHaveFocus();
  key("keydown", "Enter");
  expect(details.open).toBe(false);
  key("keyup", "Enter");
  key("keydown", " ");
  expect(details.open).toBe(false);
  key("keyup", " ");
  expect(details.open).toBe(true);
  expect(clicks).toHaveBeenCalledTimes(2);
  expect(summary).toHaveFocus();
  expect(screen.getByTestId("browser-route-pattern")).toBeVisible();
});

it("never transfers a pending Space to a different summary or targets a disclosure outside the open identity dialog", () => {
  const { details, dialog, summary, key } = originalDisclosure();
  const other = document.createElement("details");
  other.innerHTML = "<summary>Other</summary>";
  dialog.append(other);
  const different = other.firstElementChild as HTMLElement;
  summary.focus();
  key("keydown", " ");
  different.focus();
  key("keyup", " ");
  key("keydown", "Enter");
  expect(other.open).toBe(false);
  expect(details.open).toBe(false);
  dialog.removeAttribute("open");
  summary.focus();
  key("keydown", "Enter");
  expect(details.open).toBe(false);
});

it("does not activate a disclosure for consumed, composed, repeated or modified keys", () => {
  const { details, summary, key } = originalDisclosure();
  summary.focus();
  summary.addEventListener("keydown", (e) => e.preventDefault(), { once: true });
  key("keydown", "Enter");
  for (const options of [{ isComposing: true }, { repeat: true }, { altKey: true }, { ctrlKey: true }, { metaKey: true }, { shiftKey: true }]) {
    key("keydown", "Enter", options);
    expect(details.open).toBe(false);
  }
  expect(details.open).toBe(false);
});
