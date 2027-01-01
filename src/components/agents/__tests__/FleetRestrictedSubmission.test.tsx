import { act, fireEvent, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";

// Start a new group review 90 seconds after the original comparison. Both
// tickets are live at submission but only the second survives delivery.
async function prepare() {
  const at = Date.now();
  const clock = vi.spyOn(Date, "now").mockReturnValue(at);
  await entry("restricted&paidLimit=1&continuation=group&returnPayer=all&remainingReturn=paid");
  click("limited-recheck");
  await ready("limited-original-group");
  clock.mockReturnValue(at + 90_000);
  click("limited-open");
  edit("limited-amount", "5.000000002");
  edit("limited-end", deadline);
  click("return-remaining");
  edit("return-depth", "2");
  click("limited-review");
  await ready("return-series");
  for (const button of ["limited-member-1", "limited-member-2", "limited-member-3", "limited-agree", "limited-apply"]) {
    click(button);
  }
  await screen.findByTestId("confirm-dialog-confirm");
  clock.mockReturnValue(at + 299_999);
  return () => {
    clock.mockReturnValue(at + 300_001);
    act(() => fleet.setState({ tasks: [...fleet.getState().tasks] }));
  };
}

type Outcome = "success" | "rejected" | "unavailable" | "conflict" | "untrusted";

async function submit(outcome: Outcome = "success") {
  let deliver!: () => void;
  const original = confirm();
  invoke.mockImplementationOnce((_, { request }) => new Promise((resolve, reject) => {
    const { operation } = request.action;
    const receipt = acknowledgement(operation);
    receipt.budget.limitNano = "5000000002";
    receipt.budget.restrictedFunding.accounts = 3;
    deliver = () => {
      if (outcome === "rejected") return reject("orch.error.subscriptionChanged");
      if (outcome === "unavailable") return reject("orch.error.subscriptionUnavailable");
      if (outcome === "untrusted") return reject(new Error("orch.error.subscriptionChanged"));
      resolve({ generation: request.generation, result: {
        ...receipt, previousFunding: "6".repeat(64), previousAccounts: 2,
        remainingPeriods: outcome === "conflict" ? 3 : 2, readmittedAccounts: ["7".repeat(16)],
      } });
    };
  }));
  await act(async () => { fireEvent.click(original); });
  expect(writes()).toHaveLength(1);
  return async () => { await act(async () => { deliver(); }); };
}

function noResend() {
  expect(writes()).toHaveLength(1);
  expect(calls().some((op) => op.type === "cancel")).toBe(false);
  for (const id of ["limited-apply", "limited-open", "return-series", "limited-review"]) absent(id);
}

it("R2491 accepts a valid group acknowledgement after the original comparison expires", async () => {
  const expire = await prepare();
  const finish = await submit();
  expire();
  await finish();
  expect(el("limited-active")).toHaveTextContent("3 approved");
  expect(el("tools-result")).toHaveTextContent("Renewed with the approved accounts");
  expect(el("budget-read")).toHaveFocus();
  absent("independent-error");
  noResend();
});

it.each(["rejected", "conflict", "unavailable", "untrusted"] as const)(
  "R2492 invalidates old funding on a late %s result and distinguishes an exact rejection", async (outcome) => {
    const expire = await prepare();
    const finish = await submit(outcome);
    expire();
    await finish();
    expect(el("tools-error")).toHaveTextContent(outcome === "rejected" ? "renewal was declined" : "could not be verified");
    expect(el("tools-error")).not.toHaveTextContent("orch.error");
    for (const id of ["independent-error", "limited-active", "limited-recheck", "budget-history"]) absent(id);
    expect(el("budget-read")).toHaveFocus();
    noResend();
  },
);

it("R2493 keeps run tools and competing budget operations locked until delivery", async () => {
  await prepare();
  const finish = await submit();
  for (const id of ["budget-read", "budget-target", "limit", "budget-reset-date", "tools-close"]) {
    expect(el(id)).toBeDisabled();
  }
  absent("return-series");
  absent("budget-history");
  expect(el("tools-result")).toHaveTextContent("Waiting for the renewal receipt");
  const count = invoke.mock.calls.length;
  fireEvent.keyDown(el("budget-read"), { key: "Escape" });
  click("tools-close");
  click("budget-read");
  expect(invoke.mock.calls).toHaveLength(count);
  await finish();
  expect(el("limited-active")).toBeVisible();
  expect(el("tools-close")).toBeEnabled();
  noResend();
});

it.each(["vault", "subscription", "permission"])("R2494 never restores a pending receipt after transient %s loss", async (cause) => {
  await prepare();
  const finish = await submit();
  const state = fleet.getState();
  act(() => {
    if (cause === "vault") {
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
    } else if (cause === "subscription") {
      fleet.setState({ subscriptionId: "replacement" });
      fleet.setState({ subscriptionId: state.subscriptionId });
    } else {
      fleet.setState({ capabilities: state.capabilities.filter((s) => s !== "billing.restrictedGroup") });
      fleet.setState({ capabilities: state.capabilities });
    }
  });
  for (const id of ["return-series", "budget-history", "tools-result", "tools-error"]) absent(id);
  expect(el("budget-read")).toBeDisabled();
  await finish();
  for (const id of ["limited-active", "tools-result", "tools-error", "budget-history", "limited-recheck"]) absent(id);
  noResend();
});

it("R2494 times out once and ignores late success after a fresh budget read", async () => {
  await prepare();
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const finish = await submit();
  await act(async () => { vi.advanceTimersByTime(60_001); });
  expect(el("tools-error")).toHaveTextContent("could not be verified");
  expect(el("budget-read")).toBeEnabled();
  await act(async () => { click("budget-read"); });
  expect(el("budget-history")).toBeVisible();
  await finish();
  absent("limited-active");
  expect(el("budget-history")).toBeVisible();
  noResend();
});
