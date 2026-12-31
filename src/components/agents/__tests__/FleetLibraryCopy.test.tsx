import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { SessionConfig } from "../../../lib/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useSessionStore as library } from "../../../stores/sessionStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { devProfileFixture } from "../../../stubs/commands/orchestrationDevProfiles";
import { FleetDevelopmentProfiles } from "../FleetDevelopmentProfiles";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const locale = getLocale();
const path = location.href;
const target = { generation: "original", subscriptionId: "owner-sub" };
const source: SessionConfig = {
  id: "a93c363e-1e16-49cb-ba96-878b4c029fa4", name: "Dev Atlas", session_type: "Browser",
  host: "http://127.0.0.1:5173/", port: 0, group_path: null, username: null, auth_method: "None",
  options_json: JSON.stringify({ customIcon: "", autoConnect: false, shortcut: "", description: "",
    tags: "public-development", disableAiWrite: true }),
  created_at: 1700000000, updated_at: 1700000000, last_connected_at: null, sort_order: 0,
};
const secret = { ...source, id: "private", name: "Hidden account", username: "private-user",
  options_json: '{"passwordRef":"vault:private"}' };
const reload = vi.fn(async () => undefined);
const id = (name: string) => screen.getByTestId("fleet-library-" + name);
const see = (name: string) => screen.findByTestId("fleet-library-" + name);
const absent = (name: string) => expect(screen.queryByTestId("fleet-library-" + name)).toBeNull();
const click = (name: string) => fireEvent.click(id(name));
const type = (value: string) => fireEvent.change(id("name"), { target: { value } });
const dev = (name: string) => screen.getByTestId("fleet-dev-" + name);
const actions = () => invoke.mock.calls.map(([, args]) => args.request.publicCopy.type);
let recorded: Record<string, unknown> | undefined;
let completion: "none" | "saved" | "matched";

function reply(cmd: string, args: Record<string, unknown>): unknown {
  expect(cmd).toBe("orchestration_browser_session");
  const request = args.request as { publicCopy: { type: string } };
  const { type } = request.publicCopy;
  if (type === "confirm" && completion === "saved") return { ...recorded, status: "saved" };
  if (type === "readBack" && completion === "matched") {
    const check = { ...recorded };
    delete check.review;
    return { ...check, status: "matched" };
  }
  const preview = devProfileFixture(args, target);
  if (type === "approveSource") {
    if (!preview || preview instanceof Promise) throw new Error("Expected the second approval stage");
    recorded = { ...preview };
    delete recorded.expiresAtMs;
  }
  return preview;
}

beforeEach(() => {
  setLocale("en");
  window.history.replaceState({}, "", "/?fleetFixture=library-copy");
  fleet.setState({ ...fleet.getInitialState(), ...target, connected: true, loading: false,
    windowLabel: "main", capabilities: ["session.devBrowser", "session.copyPublic"] }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked", requiresUnlock: false }, true);
  library.setState({ ...library.getInitialState(), loaded: true, sessions: [source, secret], selectedSessionId: source.id,
    selectedSessionIds: [source.id], loadSessions: reload }, true);
  recorded = undefined;
  completion = "none";
  reload.mockClear();
  invoke.mockReset().mockImplementation(reply);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  window.history.replaceState({}, "", path);
  setLocale(locale);
  fleet.setState(fleet.getInitialState(), true);
  library.setState(library.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

function enter() {
  render(<AppDialogProvider><FleetDevelopmentProfiles /></AppDialogProvider>);
  fireEvent.click(dev("open"));
  expect(dev("name")).toHaveFocus();
}

function open() {
  enter();
  click("open");
  expect(id("name")).toHaveFocus();
  expect(invoke).not.toHaveBeenCalled();
}

async function inspect() {
  type("Preview");
  click("inspect");
  await see("purpose");
  expect(id("edit")).toHaveFocus();
  expect(id("approve")).toBeDisabled();
}

async function approve() {
  click("purpose");
  expect(id("approve")).toBeDisabled();
  click("history");
  expect(id("approve")).toBeEnabled();
  click("approve");
  await see("consent");
  expect(id("edit")).toHaveFocus();
  expect(id("consent")).not.toBeChecked();
  expect(id("save")).toBeDisabled();
  click("consent");
  expect(id("save")).toBeEnabled();
}

async function ready() {
  open();
  await inspect();
  await approve();
}

it("preserves the existing personal dialog and requires a distinct main-window feature", () => {
  fleet.setState({ capabilities: ["session.devBrowser"] });
  enter();
  absent("open");
  expect(dev("history")).toBeEnabled();
  expect(dev("review")).toBeEnabled();
  act(() => fleet.setState({ windowLabel: "detached", capabilities: ["session.devBrowser", "session.copyPublic"] }));
  expect(screen.queryByTestId("fleet-dev-open")).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
});

it("shows setup instructions without exposing private, missing or mixed selections", () => {
  library.setState({ selectedSessionIds: [source.id, secret.id] });
  enter();
  for (const selectedSessionIds of [[source.id, secret.id], [secret.id], [], ["unknown"]]) {
    act(() => library.setState({ selectedSessionIds, selectedSessionId: selectedSessionIds[0] ?? null }));
    click("open");
    expect(id("setup")).toHaveTextContent("public-development");
    expect(id("setup")).toHaveTextContent("disable AI writes");
    expect(id("panel")).not.toHaveTextContent(/private|Hidden account|Atlas|vault:/);
    expect(id("back")).toHaveFocus();
    absent("inspect");
    click("back");
    expect(id("open")).toHaveFocus();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("retains the current shortcut form after returning from the separate selected-session view", () => {
  enter();
  fireEvent.change(dev("name"), { target: { value: "Earlier" } });
  click("open");
  expect(id("source")).toHaveTextContent("Dev Atlas");
  expect(id("source")).toHaveTextContent(source.host);
  expect(id("source").querySelector("a")).toBeNull();
  expect(id("scope")).toHaveTextContent("no tag, credentials");
  expect(id("scope")).toHaveTextContent("normal backups");
  click("back");
  expect(dev("name")).toHaveValue("Earlier");
  expect(id("open")).toHaveFocus();
});

it("keeps composition and shortcuts inert, validates locally and handles Enter exactly once", async () => {
  open();
  type("Atlas");
  click("inspect");
  expect(id("name")).toHaveFocus();
  expect(id("name")).toHaveAttribute("aria-invalid", "true");
  expect(id("error")).toHaveTextContent("different label");
  type("Preview");
  for (const event of [{ isComposing: true }, { keyCode: 229 }, { ctrlKey: true }, { altKey: true },
    { shiftKey: true }, { metaKey: true }, { repeat: true }]) fireEvent.keyDown(id("name"), { key: "Enter", ...event });
  fireEvent.keyDown(id("name"), { key: "Escape", isComposing: true });
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.keyDown(id("name"), { key: "Enter" });
  expect(await see("step")).toHaveTextContent("1 of 2");
  expect(actions()).toEqual(["inspect"]);
  expect(id("history-note")).toHaveTextContent("does not prove");
  absent("save");
});

it("consumes a separate cancellation at each step and starts with all checks cleared", async () => {
  open();
  await inspect();
  click("purpose");
  click("edit");
  expect(await see("name")).toHaveValue("Preview");
  click("inspect");
  expect(await see("purpose")).not.toBeChecked();
  await approve();
  click("edit");
  expect(await see("name")).toHaveFocus();
  click("inspect");
  expect(await see("history")).not.toBeChecked();
  expect(actions()).toEqual(["inspect", "dismiss", "inspect", "approveSource", "dismiss", "inspect"]);
});

it("withdraws a held ticket only after the owner chooses to discard in the original window", async () => {
  open();
  await inspect();
  fireEvent.keyDown(id("edit"), { key: "Escape" });
  fireEvent.click(await screen.findByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-cancel")).toBeNull());
  expect(id("purpose")).toBeEnabled();
  expect(actions()).toEqual(["inspect"]);
  click("back");
  fireEvent.click(await screen.findByTestId("confirm-dialog-confirm"));
  await see("open");
  expect(actions()).toEqual(["inspect", "dismiss"]);
  expect(id("open")).toHaveFocus();
});

it("shows progress for the delayed browser check and accepts no decision before it completes", async () => {
  vi.useFakeTimers();
  window.history.replaceState({}, "", "/?fleetFixture=library-copy&delayCopy=1");
  open();
  type("Preview");
  click("inspect");
  expect(id("pending")).toHaveTextContent("Checking the current bookmark");
  expect(id("inspect")).toBeDisabled();
  expect(id("name")).toBeDisabled();
  absent("save");
  await act(async () => { await vi.advanceTimersByTimeAsync(1_250); });
  absent("pending");
  expect(id("edit")).toHaveFocus();
  expect(id("approve")).toBeDisabled();
  expect(actions()).toEqual(["inspect"]);
});

it("projects the verified copy to the existing session list once without touching credentials or selecting it", async () => {
  completion = "saved";
  await ready();
  click("save");
  expect(await see("result")).toHaveTextContent("Saved one copy");
  expect(id("target")).toHaveTextContent("Dev · Preview");
  const state = library.getState();
  expect(state.sessions).toHaveLength(3);
  expect(state.sessions[0]).toBe(source);
  expect(state.sessions[2]).toBe(secret);
  expect(state.sessions[1]).toEqual({
    ...source, name: "Dev · Preview", options_json: JSON.stringify({ disableAiWrite: true }),
    id: expect.any(String), created_at: expect.any(Number), updated_at: expect.any(Number),
  });
  expect(state.sessions[1].id).not.toBe(source.id);
  expect(state.selectedSessionIds).toEqual([source.id]);
  expect(state.selectedSessionId).toBe(source.id);
  expect(reload).not.toHaveBeenCalled();
  expect(actions()).toEqual(["inspect", "approveSource", "confirm"]);
  expect(JSON.stringify(invoke.mock.calls)).not.toMatch(/Hidden account|private-user|vault:|options_json|auth_method/);
  absent("save");
  absent("check");
});

it("keeps the result unconfirmed in a browser and permits only a read-only follow-up", async () => {
  await ready();
  click("save");
  expect(await see("lost")).toHaveTextContent("Save not verified");
  expect(id("check")).toHaveFocus();
  click("check");
  expect(await see("error")).toHaveTextContent("No new save");
  expect(library.getState().sessions).toEqual([source, secret]);
  expect(actions()).toEqual(["inspect", "approveSource", "confirm", "readBack"]);
  absent("save");
  absent("result");
});

it("can reconcile a lost save response by verified readback without repeating the write", async () => {
  completion = "matched";
  await ready();
  click("save");
  await see("lost");
  click("check");
  expect(await see("result")).toHaveTextContent("match this approval");
  expect(library.getState().sessions.map((s) => s.name)).toContain("Dev · Preview");
  expect(actions()).toEqual(["inspect", "approveSource", "confirm", "readBack"]);
  absent("lost");
  absent("save");
});

it("does not overwrite a library entry added concurrently to the current renderer", async () => {
  completion = "saved";
  await ready();
  const conflict = { ...secret, name: "Dev · Preview" };
  act(() => library.setState({ sessions: [source, conflict] }));
  click("save");
  expect(await see("result")).toHaveTextContent("list has changed");
  expect(library.getState().sessions).toEqual([source, conflict]);
  expect(reload).not.toHaveBeenCalled();
});

it("withdraws on a selection change even if the original row returns before React renders", async () => {
  await ready();
  act(() => {
    library.getState().setSelectedSession(secret.id);
    library.getState().setSelectedSession(source.id);
  });
  expect(id("error")).toHaveTextContent("selection changed");
  absent("source");
  absent("save");
  expect(actions()).toEqual(["inspect", "approveSource", "dismiss"]);
  expect(id("panel")).not.toHaveTextContent("Atlas");
});

it("drops the review after an ordinary edit replaces the selected record", async () => {
  open();
  await inspect();
  act(() => library.setState({ sessions: [{ ...source, last_connected_at: 1 }, secret] }));
  expect(id("error")).toHaveTextContent("selection changed");
  expect(actions()).toEqual(["inspect", "dismiss"]);
  absent("approve");
});

it("preserves the chosen public identity and individual decisions across a language switch", async () => {
  open();
  await inspect();
  act(() => setLocale("zh-CN"));
  expect(id("scope")).toHaveTextContent("禁止 AI 写入");
  expect(id("history-note")).toHaveTextContent("并不能证明");
  expect(id("source")).toHaveTextContent("Dev Atlas");
  expect(id("approve")).toBeDisabled();
  await approve();
  expect(id("step")).toHaveTextContent("第 2 步");
  expect(id("save")).toHaveTextContent("保存此副本");
  click("save");
  expect(await see("lost")).toHaveTextContent("切勿重复保存");
});

it("expires the current stage at the original deadline and never auto-applies an approved choice", async () => {
  vi.useFakeTimers();
  open();
  type("Preview");
  await act(async () => { click("inspect"); });
  click("purpose");
  click("history");
  await act(async () => { await vi.advanceTimersByTimeAsync(65_000); });
  await act(async () => { click("approve"); });
  click("consent");
  expect(id("save")).toBeEnabled();
  await act(async () => { await vi.advanceTimersByTimeAsync(25_100); });
  expect(id("error")).toHaveTextContent("expired");
  expect(id("name")).toHaveFocus();
  absent("save");
  expect(actions()).toEqual(["inspect", "approveSource", "dismiss"]);
});

it("never repeats a pending write and fences Escape until a verified reply", async () => {
  await ready();
  let finish!: (reply: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  click("save");
  expect(id("pending")).toHaveTextContent("write finishes");
  expect(id("save")).toHaveAttribute("aria-busy", "true");
  expect(id("save")).toBeDisabled();
  expect(dev("close")).toBeDisabled();
  fireEvent.keyDown(id("save"), { key: "Escape" });
  click("save");
  expect(actions()).toEqual(["inspect", "approveSource", "confirm"]);
  await act(async () => { finish({ ...recorded, status: "saved" }); });
  expect(id("result")).toHaveTextContent("Saved one copy");
  expect(dev("close")).toBeEnabled();
  fireEvent.click(dev("close"));
  await waitFor(() => expect(screen.queryByTestId("fleet-dev-modal")).toBeNull());
  expect(dev("open")).toHaveFocus();
});

it("discards a late save after a timeout and keeps the readback-only recovery path", async () => {
  vi.useFakeTimers();
  open();
  type("Preview");
  await act(async () => { click("inspect"); });
  click("purpose");
  click("history");
  await act(async () => { click("approve"); });
  click("consent");
  let finish!: (reply: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  click("save");
  await act(async () => { await vi.advanceTimersByTimeAsync(15_020); });
  expect(id("check")).toBeEnabled();
  absent("save");
  await act(async () => { finish({ ...recorded, status: "saved" }); });
  expect(id("lost")).toHaveTextContent("Save not verified");
  expect(library.getState().sessions).toEqual([source, secret]);
  absent("result");
});

it("prevents exposing an unacknowledged write to a replacement selection", async () => {
  await ready();
  let finish!: (reply: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  click("save");
  act(() => library.getState().setSelectedSession(secret.id));
  expect(id("error")).toHaveTextContent("Check Sessions");
  await act(async () => { finish({ ...recorded, status: "saved" }); });
  expect(library.getState().sessions).toEqual([source, secret]);
  expect(library.getState().selectedSessionId).toBe(secret.id);
  expect(id("panel")).not.toHaveTextContent(/private-user|Atlas|Preview/);
  absent("result");
});

it("closes the panel and never updates Sessions from a late response after an authority change", async () => {
  for (const change of ["window", "vault", "generation", "subscription", "capability"]) {
    await ready();
    let finish!: (reply: unknown) => void;
    invoke.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
    click("save");
    act(() => {
      if (change === "window") fleet.setState({ windowLabel: "detached" });
      if (change === "vault") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
      if (change === "generation") fleet.setState({ generation: "another" });
      if (change === "subscription") fleet.setState({ subscriptionId: "replacement" });
      if (change === "capability") fleet.setState({ capabilities: ["session.devBrowser"] });
    });
    absent("panel");
    await act(async () => { finish({ ...recorded, status: "saved" }); });
    expect(library.getState().sessions).toEqual([source, secret]);
    expect(actions()).toEqual(["inspect", "approveSource", "confirm"]);
    cleanup();
    invoke.mockClear();
    fleet.setState({ ...target, windowLabel: "main", capabilities: ["session.devBrowser", "session.copyPublic"] });
  }
});

it("fails closed on untrusted backend text and requires a completely new source review", async () => {
  open();
  type("Preview");
  invoke.mockRejectedValueOnce(new Error("secret marker vault:do-not-render"));
  click("inspect");
  expect(await see("error")).toHaveTextContent("Could not verify");
  expect(id("panel")).not.toHaveTextContent("secret marker");
  expect(id("name")).toHaveFocus();
  click("inspect");
  expect(await see("purpose")).not.toBeChecked();
  expect(id("approve")).toBeDisabled();
});

it("always requires an unlocked Vault and a writable original owner to enter the dialog", () => {
  vault.setState({ state: "locked" });
  render(<FleetDevelopmentProfiles />);
  expect(screen.queryByTestId("fleet-dev-open")).toBeNull();
  act(() => vault.setState({ state: "unlocked", transitionPending: true }));
  expect(screen.queryByTestId("fleet-dev-open")).toBeNull();
  act(() => vault.setState({ transitionPending: false }));
  expect(dev("open")).toBeEnabled();
  act(() => fleet.setState({ loading: true }));
  expect(screen.queryByTestId("fleet-dev-open")).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
});
