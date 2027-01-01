import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OfflineAnswer } from "../../../lib/orchestration/acpOutput";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const original = { url: window.location.href, locale: getLocale() };
const command = "orchestration_acp_background";
const read = "fleet-output-read";
const submit = "confirm-dialog-confirm";
const status = "fleet-output-status";
const files = "fleet-turn-batch-contents";
const prior = "fleet-turn-file-prior";
const click = (id: string) => fireEvent.click(screen.getByTestId(id));
const absent = (id: string) => expect(screen.queryByTestId(id)).toBeNull();
const actions = () => invoke.mock.calls.filter(([cmd]) => cmd === command).map(([, args]) => args.request.action);
const writes = () => actions().filter(({ type }) => type.startsWith("follow") || type === "reportText");

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(original.locale);
  window.history.replaceState({}, "", original.url);
});

async function open(formats = "&turnJsonl=prior&turnNdjson=pick") {
  window.history.replaceState({}, "", "/?fleetFixture=acp-linux-workspace&output=1&workspace=1&original=1"
    + "&follow=1&turnSeries=1&turnFile=known&turnWorkspace=choose" + formats);
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-141"));
  fireEvent.click(await screen.findByTestId(read));
}

async function review(add: boolean) {
  await open();
  expect(await screen.findByTestId(prior)).toHaveTextContent("2 public JSON Lines files");
  if (add) {
    click("fleet-turn-ndjson-pick");
    await screen.findByTestId(files, {}, { timeout: 6000 });
  }
  fireEvent.change(screen.getByTestId("fleet-follow-text"), { target: { value: "Compare measurements" } });
  if (add) {
    click("fleet-turn-batch-approve-1");
    click("fleet-turn-batch-approve-2");
    click("fleet-turn-file-retain");
  }
  click("fleet-turn-file-agree");
  if (add) click("fleet-turn-ndjson-consent");
  click("fleet-turn-jsonl-consent");
  click("fleet-follow-reuse");
  click("fleet-follow-consent");
  click("fleet-follow-review");
  await screen.findByTestId(submit);
  invoke.mockClear();
}

it.each(["release", "format", "snapshot", "answer", "expiry", "error"])(
  "stops before sending when the confirmed workspace has a changed %s", async (change) => {
    await review(true);
    invoke.mockImplementation(async (cmd, args) => {
      const reply = await invokeOrchestration<OfflineAnswer>(cmd, args);
      if (cmd !== command || args.request.action.type !== "readText") return reply;
      const history = reply.conversation!;
      if (change === "release") history.added!.release = "5".repeat(64);
      if (change === "format") history.added = { turn: 2, files: 2, bytes: 51, release: "f".repeat(64), ndjson: true };
      if (change === "snapshot") history.original!.files++;
      if (change === "answer") reply.messages.reverse();
      if (change === "expiry") reply.expiresAtMs--;
      if (change === "error") throw new Error("Original session unavailable");
      return reply;
    });
    await act(async () => { click(submit); });
    expect(writes()).toHaveLength(0);
    expect(await screen.findByTestId(status)).toHaveTextContent("Nothing was sent");
    expect(actions()).toEqual([{ type: "readText" }, {
      type: "dismissTurnFile", release: "2".repeat(64), review: "b".repeat(64),
    }]);
    absent(files);
    absent(prior);
    absent("fleet-follow-refresh");
    expect(screen.getByTestId(read)).toBeEnabled();
    invoke.mockImplementation(invokeOrchestration);
    click(read);
    expect(await screen.findByTestId(prior)).toHaveTextContent("2 public JSON Lines files");
    expect(screen.getByTestId("fleet-turn-jsonl-consent")).not.toBeChecked();
    absent(files);
    expect(writes()).toHaveLength(0);
  },
);

it.each([true, false])("withdraws the final read after a brief revocation, with a fresh group = %s", async (add) => {
  await review(add);
  let finish!: () => void;
  invoke.mockImplementationOnce((cmd, args) => new Promise((resolve) => {
    finish = () => resolve(invokeOrchestration(cmd, args));
  }));
  await act(async () => { click(submit); });
  expect(actions()).toEqual([{ type: "readText" }]);
  expect(screen.getByTestId("fleet-output")).toHaveAttribute("aria-busy", "true");
  const before = fleet.getState();
  act(() => {
    fleet.setState({ capabilities: before.capabilities.filter((item) => item !== "acp.turnJsonl") });
    fleet.setState(before, true);
  });
  await waitFor(() => absent(prior));
  absent(status);
  expect(screen.getByTestId(read)).toBeEnabled();
  click(read);
  await screen.findByTestId(prior);
  await act(async () => finish());
  expect(screen.getByTestId("fleet-turn-jsonl-consent")).not.toBeChecked();
  expect(actions().filter(({ type }) => type === "dismissTurnFile")).toHaveLength(add ? 1 : 0);
  expect(writes()).toHaveLength(0);
  absent(status);
});

it("can reuse a verified history without reopening or resending the earlier group", async () => {
  await review(false);
  await act(async () => { click(submit); });
  expect(actions().map(({ type }) => type)).toEqual(["readText", "followTurnJsonl"]);
  expect(writes()[0]).toMatchObject({ reviewedJsonl: true, approval: { kind: "reuse",
    added: { turn: 2, release: "f".repeat(64), files: 2, bytes: 51, jsonl: true },
  } });
  expect(await screen.findByTestId(status)).toHaveTextContent("Delivery is uncertain");
  absent(read);
});

it("times out checking a retained group without reporting an uncertain write or reusing the old decision", async () => {
  await review(false);
  vi.useFakeTimers();
  let finish!: () => void;
  invoke.mockImplementationOnce((cmd, args) => new Promise((resolve) => {
    finish = () => resolve(invokeOrchestration(cmd, args));
  }));
  await act(async () => { click(submit); });
  expect(actions()).toEqual([{ type: "readText" }]);
  await act(async () => { await vi.advanceTimersByTimeAsync(3001); });
  expect(screen.getByTestId(status)).toHaveTextContent("Nothing was sent");
  expect(screen.getByTestId(read)).toBeEnabled();
  await act(async () => finish());
  expect(writes()).toHaveLength(0);
  absent(prior);
});

it("hides a recovered NDJSON history which uses the answer review as its file release", async () => {
  await open("&turnNdjson=reviewAlias");
  expect(await screen.findByTestId(status)).toHaveTextContent("No verified answer is available");
  absent("fleet-output-text");
  absent(prior);
  absent("fleet-turn-ndjson-consent");
  absent("fleet-follow-review");
  expect(screen.getByTestId(read)).toBeEnabled();
  expect(actions()).toEqual([{ type: "readText" }]);
});

it("checks a replacement note against the previous JSON Lines files and discards NDJSON consent", async () => {
  await review(true);
  await act(async () => { click("confirm-dialog-cancel"); });
  click("fleet-turn-batch-remove");
  expect(screen.getByTestId(prior)).toHaveTextContent("2 public JSON Lines files");
  absent("fleet-turn-ndjson-consent");
  click("fleet-turn-file-pick");
  await screen.findByTestId("fleet-turn-file-preview", {}, { timeout: 6000 });
  fireEvent.change(screen.getByTestId("fleet-follow-text"), { target: { value: "Compare the earlier figures with this public note" } });
  for (const id of ["fleet-turn-file-agree", "fleet-turn-file-retain", "fleet-follow-reuse", "fleet-follow-consent"]) {
    expect(screen.getByTestId(id)).not.toBeChecked();
    click(id);
  }
  expect(screen.getByTestId("fleet-follow-review")).toBeDisabled();
  click("fleet-turn-jsonl-consent");
  click("fleet-follow-review");
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("examples/summary.md");
  expect(message).toHaveTextContent("all JSON Lines values are public");
  expect(message).not.toHaveTextContent("NDJSON");
  invoke.mockClear();
  await act(async () => { click(submit); });
  expect(actions().map(({ type }) => type)).toEqual(["readText", "followTurnJsonl"]);
  expect(writes()[0]).toMatchObject({ reviewedJsonl: true, approval: { kind: "extend",
    known: [{ files: 2, jsonl: true }], added: { turn: 3, bytes: 51 },
  } });
  expect(writes()[0]).not.toHaveProperty("reviewedNdjson");
  expect(await screen.findByTestId(status)).toHaveTextContent("File delivery could not be verified");
  absent("fleet-follow-review");
});
