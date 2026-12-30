import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";
import { setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";

const mode = "restricted&continuation=group&paidLimit=1&paidExpiry=1&endedPayers=1";
const alias = "e".repeat(16);
const ended = { previousFunding: "6".repeat(64), previousAccounts: 2, retireExpiredPayers: true,
  exitingAccounts: [alias], endedPayers: [alias] };

async function discover(roster: boolean) {
  await entry(mode + (roster ? "&mixedExits=1&expiredRoster=1&unusedLimit=inactive" : ""));
  const toggle = el("ended-payer-option");
  expect(toggle).not.toBeChecked();
  const button = roster ? "expired-roster-check" : "expired-payer-check";
  click(button);
  await ready("independent-error");
  absent("expired-payers");
  click("ended-payer-option");
  click(button);
  const group = await ready("expired-payers");
  expect(group).toHaveTextContent("personal limit expired 2020-01-01T00:00:00.000Z");
  expect(group).toHaveTextContent("signed subscription ended 2020-01-02T00:00:00.000Z");
  expect(group).not.toHaveTextContent("subscription is still active");
  absent("direct-open-1");
  absent("direct-open-2");
  absent("limited-open");
  expect(calls()).toHaveLength(0);
}

async function approve(roster = false) {
  await discover(roster);
  click(roster ? "limited-mixed" : "limited-subset");
  edit("limited-amount", "3.000000001");
  edit("limited-end", deadline);
  expect(el("limited-review")).toBeDisabled();
  expect(el("limited-exit-1")).toBeDisabled();
  click("limited-exit-2");
  click("limited-review");
  expect(await ready("ended-payer-summary")).toHaveTextContent("No future usage is authorized");
  expect(calls()[0]).toMatchObject({ type: roster ? "recheckExpiredRoster" : "recheckExpiredPayers",
    includeEndedSubscriptions: true, exitingAccounts: [alias] });
  expect(el("limited-member-2").parentElement).toHaveTextContent("This period costs USD 1");
  expect(el("limited-member-2").parentElement).toHaveTextContent(alias);
  click("limited-member-1");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-2");
  if (roster) {
    expect(el("limited-agree")).toBeDisabled();
    click("limited-member-3");
  }
  click("limited-agree");
  click("limited-apply");
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const value of [alias, "The subscription for", "2020-01-02T00:00:00.000Z", "2020-01-01T00:00:00.000Z",
    "No future usage is authorized", "3.000000001"]) expect(message).toHaveTextContent(value);
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
}

it.each([true, false])("keeps a signed closed account separate from any absent accounts (%s)", async (roster) => {
  await approve(roster);
  const proof = { ...ended, ...(roster ? { previousAccounts: 3, combinedExit: true, retireInactive: true } : {}) };
  invoke.mockImplementationOnce(async (_, { request }) => ({ generation: request.generation, result: {
    ...acknowledgement(request.action.operation), ...proof,
  } }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject(proof);
  expect(writes()[0].consents[1]).toMatchObject({ type: "leave", accountAlias: alias, settledNano: "1000000000" });
});

it("clears all dated evidence on opt-out and displays both signed instants in Chinese", async () => {
  await discover(false);
  act(() => setLocale("zh-CN"));
  expect(el("expired-payers")).toHaveTextContent("签发订阅结束时间 2020-01-02T00:00:00.000Z");
  click("ended-payer-option");
  absent("expired-payers");
  absent("limited-subset");
  expect(writes()).toHaveLength(0);
});

it.each(["vault", "capability", "subscription"])("withdraws a live ended-account decision on %s change", async (reason) => {
  await approve();
  const prior = confirm();
  act(() => {
    if (reason === "vault") vault.setState({ transitionPending: true });
    else if (reason === "capability") fleet.setState({ capabilities: fleet.getState().capabilities.filter((s) =>
      s !== "billing.restrictedEndedPayers") });
    else fleet.setState({ subscriptionId: "other" });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(prior);
  absent("ended-payer-summary");
  expect(writes()).toHaveLength(0);
});

it.each(["omitted", "active", "wrong", "duplicate", "late-limit"])("rejects an %s ended-account projection before consent", async (fault) => {
  await entry(mode);
  click("ended-payer-option");
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration<{ result?: { status: string; endedPayers?: string[];
      expiredPayers: { resetAtMs: number }[]; accounts: { state: string }[] } }>(cmd, args);
    if (reply.result?.status === "compared") {
      if (fault === "omitted") delete reply.result.endedPayers;
      if (fault === "active") reply.result.accounts[1].state = "current";
      if (fault === "wrong") reply.result.endedPayers = ["1".repeat(16)];
      if (fault === "duplicate") reply.result.endedPayers = [alias, alias];
      if (fault === "late-limit") reply.result.expiredPayers[0].resetAtMs = Date.UTC(2020, 0, 3);
    }
    return reply;
  });
  click("expired-payer-check");
  await ready("independent-error");
  absent("limited-subset");
  absent("expired-payers");
});

it("withholds success when a final receipt understates the closed list", async () => {
  await approve();
  invoke.mockImplementationOnce(async (_, { request }) => ({ generation: request.generation, result: {
    ...acknowledgement(request.action.operation), ...ended, endedPayers: [],
  } }));
  await act(async () => { fireEvent.click(confirm()); });
  await ready("tools-error");
  expect(writes()).toHaveLength(1);
  absent("limited-active");
});
