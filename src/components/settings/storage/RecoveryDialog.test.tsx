import { useState } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { notifyClipboardWritten } from "../../../lib/clipboardOwnership";
import { useVaultStore } from "../../../stores/vaultStore";
import { LegacyRecoveryField, RecoveryDialog, type DisplayedRecovery } from "./RecoveryDialog";

const syntheticCode = "synthetic-display-only";
const get = (key: string) => screen.getByTestId("storage-recovery-" + key);
const clipboardDescriptor = Object.getOwnPropertyDescriptor(navigator, "clipboard");
let clipboard = "";
const writeText = vi.fn(async (next: string) => { clipboard = next; });
const readText = vi.fn(async () => clipboard);

function Viewer() {
  const [value, setValue] = useState<DisplayedRecovery | undefined>({
    code: syntheticCode, id: "fixture", target: null, label: "Sample only",
    expires: Date.now() + 30_000, ttl: 30, creating: false,
  });
  return value && <RecoveryDialog recovery={value} close={() => setValue(undefined)} create={() => {}} />;
}

async function copy() {
  await act(async () => {
    fireEvent.click(get("copy"));
    await vi.waitFor(() => expect(writeText).toHaveBeenCalledTimes(1));
  });
  expect(clipboard).toBe(syntheticCode);
}

beforeEach(() => {
  setLocale("en");
  vi.clearAllMocks();
  vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
  clipboard = "";
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText, readText } });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  if (clipboardDescriptor) Object.defineProperty(navigator, "clipboard", clipboardDescriptor);
  else Reflect.deleteProperty(navigator, "clipboard");
});

it("never inserts the real code in the masked field and expires at the original deadline after repeated show/hide", async () => {
  render(<Viewer />);
  expect(get("code")).toHaveAttribute("type", "password");
  expect(document.body.innerHTML).not.toContain(syntheticCode);
  fireEvent.click(get("show"));
  expect(get("code")).toHaveValue(syntheticCode);
  fireEvent.click(get("show"));
  expect(document.body.innerHTML).not.toContain(syntheticCode);
  await act(async () => vi.advanceTimersByTimeAsync(29_999));
  fireEvent.click(get("show"));
  expect(get("code")).toHaveAttribute("type", "text");
  await act(async () => vi.advanceTimersByTimeAsync(1));
  expect(screen.queryByTestId("storage-recovery-dialog")).toBeNull();
  expect(document.body.innerHTML).not.toContain(syntheticCode);
  expect(writeText).not.toHaveBeenCalled();
});

it("clears this app's unchanged clipboard entry even after the viewer is closed", async () => {
  render(<Viewer />);
  await copy();
  fireEvent.click(get("close"));
  await act(async () => vi.advanceTimersByTimeAsync(30_000));
  await vi.waitFor(() => expect(writeText).toHaveBeenLastCalledWith(""));
  expect(clipboard).toBe("");
  expect(readText).toHaveBeenCalledTimes(2);
});

it.each(["other app", "in-app", "changed during verification"])("does not erase a later %s copy", async (source) => {
  render(<Viewer />);
  await copy();
  if (source === "changed during verification") {
    readText.mockImplementationOnce(async () => {
      clipboard = "another value";
      return syntheticCode;
    });
  } else clipboard = "another value";
  if (source === "in-app") notifyClipboardWritten();
  await act(async () => vi.advanceTimersByTimeAsync(30_000));
  if (source === "changed during verification") await vi.waitFor(() => expect(readText).toHaveBeenCalledTimes(2));
  if (source === "in-app") expect(readText).not.toHaveBeenCalled();
  expect(writeText).toHaveBeenCalledTimes(1);
  expect(clipboard).toBe("another value");
});

it("masks the original uncommitted legacy code on timeout, focus loss and vault transition without regenerating it", async () => {
  render(<LegacyRecoveryField code={syntheticCode} testId="sample-legacy" />);
  const input = screen.getByTestId("sample-legacy");
  const show = () => fireEvent.click(screen.getByTestId("storage-legacy-show"));
  expect(input).toHaveAttribute("type", "password");
  show();
  expect(input).toHaveAttribute("type", "text");
  fireEvent(window, new Event("blur"));
  expect(input).toHaveAttribute("type", "password");
  show();
  await act(async () => vi.advanceTimersByTimeAsync(30_000));
  expect(input).toHaveAttribute("type", "password");
  show();
  act(() => useVaultStore.setState((state) => ({ securityEpoch: state.securityEpoch + 1 })));
  expect(input).toHaveAttribute("type", "password");
  expect(input).toHaveValue(syntheticCode);
});
