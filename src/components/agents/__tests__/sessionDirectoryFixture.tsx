import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const locale = getLocale();
const path = "/?fleetFixture=session-directory";
const endpoint = "orchestration_browser_session";
const id = (key: string) => screen.getByTestId("fleet-sessions-dir-" + key);
const click = (key: string) => fireEvent.click(id(key));
const input = (key: string, value: string) => fireEvent.change(id(key), { target: { value } });
const shown = (key: string) => screen.findByTestId("fleet-sessions-dir-" + key);
const absent = (key: string) => screen.queryByTestId("fleet-sessions-dir-" + key);
const requests = (type: string) => invoke.mock.calls
  .filter(([name, args]) => name === endpoint && args.request.profile?.request?.command.type === type)
  .map(([, args]) => args.request.profile.request);
const other = (key: string) => screen.getByTestId("fleet-" + key);
const source = (index: number) => "ca455ef4-b017-415d-a927-" + String(4000 - index).padStart(12, "0");

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  window.history.replaceState({}, "", path);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", original);
});

async function open(extra = "") {
  window.history.replaceState({}, "", path + extra);
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  await waitFor(() => expect(id("open")).toBeEnabled());
}

function add(index: number, purpose: string) {
  input("source", source(index));
  expect(id("add")).toBeDisabled();
  input("purpose", purpose);
  expect(id("add")).toBeEnabled();
  click("add");
  expect(id("add")).toBeDisabled();
}

async function prepare() {
  click("open");
  expect(await shown("source")).toHaveFocus();
  add(0, "frontend");
  expect(id("preview")).toBeDisabled();
  click("older");
  await shown("newest");
  add(10, "api");
  expect(id("preview")).toBeEnabled();
}

async function preview() {
  await prepare();
  click("preview");
  await shown("review");
  expect(id("dismiss")).toHaveFocus();
  expect(id("allow")).toBeDisabled();
  expect(id("one")).not.toBeChecked();
  expect(id("agree-1")).not.toBeChecked();
  expect(id("agree-2")).not.toBeChecked();
}

function agree() {
  click("agree-2");
  click("agree-1");
  expect(id("allow")).toBeDisabled();
  click("one");
  expect(id("allow")).toBeEnabled();
  click("allow");
}

export { absent, add, agree, click, endpoint, id, invoke, open, other, prepare, preview, requests, shown, source };
