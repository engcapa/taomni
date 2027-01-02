import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetAutomationModal } from "../FleetAutomationModal";

type Request = { requestId: string; command: string; params: Record<string, unknown> };
const invoke = vi.hoisted(() => vi.fn<(cmd: string, args?: Record<string, unknown>) => Promise<unknown>>());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const original = { url: location.href, locale: getLocale() };
const read = "fleet-webhook-receipts-read";
const result = "fleet-webhook-receipts-result";
const select = "fleet-automation-select";
const target = { generation: "current", triggerId: "release-hook", projectId: "release", enabled: true };

beforeEach(() => {
  history.replaceState({}, "", "/?fleetFixture=webhook-receipts");
  resetOrchestrationStub();
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ ...fleet.getInitialState(), connected: true, subscriptionId: "sub-1",
    windowLabel: "main", loading: false, generation: "current" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
  setLocale("en");
});

afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  setLocale(original.locale);
  history.replaceState({}, "", original.url);
});

const reads = () => invoke.mock.calls.flatMap(([, args]) => {
  const req = args?.request as Request | undefined;
  return req?.params.webhookReceipts ? [req] : [];
});

async function open() {
  render(<FleetAutomationModal onClose={vi.fn()} />);
  const picker = await screen.findByTestId(select);
  expect(screen.queryByTestId(read)).toBeNull();
  fireEvent.change(picker, { target: { value: "release-hook" } });
}

it("reviews one selected Webhook only on request and clears the count when the owner pauses it", async () => {
  const user = userEvent.setup();
  await open();
  expect(reads()).toHaveLength(0);
  const button = screen.getByTestId(read);
  button.focus();
  await user.keyboard("{Enter}");
  expect(await screen.findByTestId(result)).toHaveTextContent("Delivery records · 9");
  expect(screen.getByTestId(result)).toHaveTextContent("Blocked by budget · 2");
  expect(screen.getByTestId(result)).toHaveTextContent("Unverified · 1");
  expect(reads()).toMatchObject([{ command: "trigger.list", params: { webhookReceipts: target } }]);
  expect(invoke.mock.calls.every(([, args]) => (args?.request as Request).command === "trigger.list")).toBe(true);
  expect(button).toHaveFocus();
  fireEvent.click(screen.getByTestId("fleet-automation-toggle"));
  await waitFor(() => expect(screen.getByTestId("fleet-automation-toggle")).toHaveTextContent("Resume schedule"));
  expect(screen.queryByTestId(result)).toBeNull();
  expect(reads()).toHaveLength(1);
  fireEvent.click(screen.getByTestId(read));
  expect(await screen.findByTestId(result)).toHaveTextContent("Expired · 4");
  expect(screen.getByTestId(result)).toHaveTextContent("Blocked by budget · 0");
  expect(reads()[1].params).toEqual({ webhookReceipts: { ...target, enabled: false } });
  act(() => setLocale("zh-CN"));
  expect(screen.getByTestId(result)).toHaveTextContent("已失效 · 4");
  expect(screen.getByTestId(read)).toHaveAccessibleName("核对 Webhook 回执");
  fireEvent.change(screen.getByTestId(select), { target: { value: "daily" } });
  expect(screen.queryByTestId(result)).toBeNull();
  expect(screen.queryByTestId(read)).toBeNull();
});

it("keeps the older list usable without offering unconfirmed support", async () => {
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration<{ result: { webhookReview?: unknown } }>(cmd, args);
    delete reply.result.webhookReview;
    return reply;
  });
  await open();
  expect(screen.queryByTestId(read)).toBeNull();
  expect(screen.getByTestId("fleet-automation-toggle")).toBeEnabled();
});

it("allows a fresh read after an unverified receipt and never displays transport details", async () => {
  await open();
  invoke.mockImplementationOnce(async (cmd, args) => ({
    ...await invokeOrchestration<object>(cmd, args), next: "private/next", error: { messageKey: "private/secret" },
  }));
  fireEvent.click(screen.getByTestId(read));
  expect(await screen.findByRole("alert")).toHaveTextContent("Could not verify the delivery records");
  expect(document.body).not.toHaveTextContent("private/");
  expect(screen.queryByTestId(result)).toBeNull();
  fireEvent.click(screen.getByTestId(read));
  expect(await screen.findByTestId(result)).toHaveTextContent("Delivery records · 9");
  expect(reads()).toHaveLength(2);
  expect(reads()[0].requestId).not.toBe(reads()[1].requestId);
  expect(screen.queryByRole("alert")).toBeNull();
});

it.each(["switch", "subscription", "window", "vault", "empty", "hidden", "disconnect", "close"])(
  "drops a pending read across a transient %s even when the same target reappears",
  async (transition) => {
    await open();
    let resolve!: (v: unknown) => void;
    let reply: unknown;
    invoke.mockImplementationOnce(async (cmd, args) => {
      reply = await invokeOrchestration(cmd, args);
      return new Promise((done) => { resolve = done; });
    });
    fireEvent.click(screen.getByTestId(read));
    fireEvent.click(screen.getByTestId(read));
    await waitFor(() => expect(resolve).toBeDefined());
    expect(reads()).toHaveLength(1);
    if (transition === "switch") {
      fireEvent.change(screen.getByTestId(select), { target: { value: "daily" } });
      fireEvent.change(screen.getByTestId(select), { target: { value: "release-hook" } });
    } else if (transition === "close") {
      cleanup();
    } else {
      act(() => {
        if (transition === "hidden") {
          const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
          document.dispatchEvent(new Event("visibilitychange"));
          hidden.mockRestore();
          document.dispatchEvent(new Event("visibilitychange"));
        } else if (transition === "empty") {
          vault.setState({ state: "empty" });
          vault.setState({ state: "unlocked" });
        } else if (transition === "vault") {
          vault.setState({ transitionPending: true });
          vault.setState({ transitionPending: false });
        } else {
          const old = fleet.getState();
          fleet.setState(transition === "window" ? { windowLabel: "other" }
            : transition === "subscription" ? { subscriptionId: "different" } : { connected: false });
          fleet.setState(old);
        }
      });
    }
    await act(async () => resolve(reply));
    expect(screen.queryByTestId(result)).toBeNull();
    expect(reads()).toHaveLength(1);
    if (transition !== "close") {
      fireEvent.click(screen.getByTestId(read));
      expect(await screen.findByTestId(result)).toHaveTextContent("Delivery records · 9");
    }
  },
);

it("removes an already visible result on Vault lock and never restores it automatically", async () => {
  await open();
  fireEvent.click(screen.getByTestId(read));
  expect(await screen.findByTestId(result)).toBeVisible();
  act(() => vault.setState({ state: "locked" }));
  expect(screen.queryByTestId(result)).toBeNull();
  expect(screen.queryByTestId(read)).toBeNull();
  act(() => vault.setState({ state: "unlocked", securityEpoch: 1 }));
  expect(screen.queryByTestId(result)).toBeNull();
  expect(reads()).toHaveLength(1);
});
