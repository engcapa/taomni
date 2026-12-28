import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { readAcpPeer } from "../../../lib/orchestration/acpPeer";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = window.location.href;
const locale = getLocale();
const peer = { name: "review-example", version: "2.1.0", peerRef: "c".repeat(64) };
const el = (name: string) => screen.getByTestId("fleet-new-run-" + name);
const change = (value: string) => fireEvent.change(el("agent"), { target: { value } });
const requests = () => invoke.mock.calls.flatMap(([cmd, args]) =>
  cmd === "orchestration_request" && args.request.command === "run.plan" ? [args.request.params] : []);

beforeEach(() => {
  window.history.replaceState({}, "", "/?fleetFixture=acp-peer");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AgentsPlatformView />);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("agents-dispatch-open"));
  await screen.findByTestId("fleet-new-run-agent");
  fireEvent.change(el("objective"), { target: { value: "Inspect a fixture" } });
  fireEvent.change(el("project"), { target: { value: "example" } });
}

it("passes the peer reference from the main window to a pending plan without paths or arguments", async () => {
  await open();
  change("acp-v2");
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("review-example · 2.1.0");
  expect(screen.getByTestId("fleet-acp-peer")).not.toHaveTextContent(peer.peerRef);
  expect(screen.queryByTestId("fleet-request-model")).toBeNull();
  expect(el("scope")).toHaveValue("read");
  fireEvent.click(el("submit"));
  expect(await screen.findByTestId("fleet-plan-approve")).toBeVisible();
  expect(requests()).toEqual([{
    projectId: "example", objective: "Inspect a fixture", baseRef: "main", leadAgent: "acp-v2",
    requestedScope: ["worktree:read"], acpPeerRef: peer.peerRef,
  }]);
});

it("requires reselection after replacement, temporary absence and Vault changes", async () => {
  await open();
  change("acp-v2");
  act(() => fleet.setState({ acpV2Peer: null }));
  expect(el("submit")).toBeDisabled();
  act(() => fleet.setState({ acpV2Peer: peer }));
  expect(el("submit")).toBeDisabled();
  change("Codex");
  change("acp-v2");
  expect(el("submit")).toBeEnabled();
  act(() => fleet.setState({ acpV2Peer: { ...peer, peerRef: "a".repeat(64) } }));
  expect(el("submit")).toBeDisabled();
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("configured peer changed");
  expect(await fleet.getState().createRunWithTasks({
    projectId: "example", baseRef: "main", objective: "test", leadAgent: "acp-v2", acpPeerRef: peer.peerRef,
  })).toBe(false);
  change("Claude Code");
  change("acp-v2");
  expect(el("submit")).toBeEnabled();
  act(() => vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 }));
  expect(el("submit")).toBeDisabled();
  expect(requests()).toEqual([]);
});

it("hides the managed version without a compatible Core or for a detached window", async () => {
  window.history.replaceState({}, "", "/?fleetFixture=run-tools");
  await open();
  expect(screen.queryByRole("option", { name: "ACP v2" })).toBeNull();
  act(() => fleet.setState({ acpV2Peer: peer, windowLabel: "detached" }));
  expect(screen.queryByRole("option", { name: "ACP v2" })).toBeNull();
  act(() => { setLocale("zh-CN"); fleet.setState({ windowLabel: "main" }); });
  change("acp-v2");
  expect(screen.getByTestId("fleet-acp-peer")).toHaveTextContent("启动时仍需核对程序摘要");
  change("Codex");
  expect(screen.queryByTestId("fleet-acp-peer")).toBeNull();
});

it("never projects untrusted labels or accepts extra worker configuration", () => {
  expect(readAcpPeer(peer)).toEqual(peer);
  for (const bad of [{ version: "" }, { name: "/tmp/program" }, { version: "1\n2" },
    { args: ["--flag"] }, { peerRef: "A".repeat(64) }, { peerRef: null }]) {
    expect(readAcpPeer({ ...peer, ...bad })).toBeNull();
  }
});
