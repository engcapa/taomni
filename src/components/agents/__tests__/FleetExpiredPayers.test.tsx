import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";
import { setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";

const mode = "restricted&paidLimit=1&continuation=group&paidExpiry=1";
const expired = "e".repeat(16);
const proof = { previousAccounts: 2, previousFunding: "6".repeat(64), exitingAccounts: [expired] };

async function review(amount = "3.000000001") {
  await entry(mode);
  click("expired-payer-check");
  expect(await ready("expired-payers")).toHaveTextContent("All 2 original accounts paid this period");
  expect(el("expired-payers")).toHaveTextContent("Personal limits expired for 1");
  expect(el("expired-payers")).toHaveTextContent(expired);
  expect(el("expired-payers")).toHaveTextContent(proof.previousFunding);
  absent("limited-original-group");
  absent("limited-open");
  absent("independent-open");
  absent("lapsed-exclusion");
  expect(el("limited-subset")).toHaveTextContent("without expired payers");
  click("limited-subset");
  expect(el("limited-amount")).toHaveFocus();
  edit("limited-amount", amount);
  edit("limited-end", deadline);
  expect(el("expired-payer-notice")).toHaveTextContent(expired);
  expect(el("limited-exit-1")).toBeDisabled();
  expect(el("limited-exit-2")).not.toBeChecked();
  expect(el("limited-review")).toBeDisabled();
  click("limited-exit-2");
  expect(el("limited-review")).toBeEnabled();
}

async function approve() {
  await review();
  click("limited-review");
  expect(await ready("limited-reduced")).toHaveTextContent("1 will leave and 1 will continue");
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-member-2").parentElement).toHaveTextContent("The unused USD 2.000000001 stays unavailable");
  click("limited-member-1");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-2");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const part of [proof.previousFunding, "1".repeat(16), expired, "End funding", "USD 4.000000001",
    "This period costs USD 1", "3.000000001", "USD 2.000000001 stays unavailable"]) expect(dialog).toHaveTextContent(part);
}

it("binds one exit to its real closing charge, earlier payments, deadline and fresh receipt", async () => {
  await approve();
  expect(calls()[0]).toMatchObject({ ...proof, type: "recheckExpiredPayers" });
  invoke.mockImplementationOnce(async (_, { request }) => ({
    generation: request.generation,
    result: { ...acknowledgement(request.action.operation), ...proof, retireExpiredPayers: true },
  }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ ...proof, retireExpiredPayers: true, consents: [
    { type: "continue", accountAlias: "1".repeat(16), remainingNano: "3000000001" },
    { type: "leave", accountAlias: expired, settledNano: "1000000000", earlierNano: "1000000000",
      resetAtMs: Date.UTC(2020, 0, 1), remainingNano: "2000000001" },
  ] });
  for (const name of ["retireLapsed", "retireInactive", "combinedExit"]) expect(writes()[0]).not.toHaveProperty(name);
});

it("requires fresh human selection and excludes all expired balance even for one excess nanodollar", async () => {
  await review("3.000000002");
  click("limited-exit-2");
  expect(el("limited-review")).toBeDisabled();
  click("limited-exit-2");
  act(() => setLocale("zh-CN"));
  expect(el("expired-payer-notice")).toHaveTextContent("只有其余账户可为新任务出资");
  click("limited-review");
  await ready("limited-error");
  absent("limited-apply");
  click("limited-close");
  await waitFor(() => expect(el("expired-payer-check")).toHaveFocus());
  expect(writes()).toHaveLength(0);
});

it.each(["missing", "rewritten", "earlier payment", "unpaid", "foreign"])("refuses %s expired-payer receipts", async (fault) => {
  await approve();
  invoke.mockImplementationOnce(async (_, { request }) => {
    const response = acknowledgement(request.action.operation);
    const rows = response.consents as { resetAtMs: number; earlierNano: string }[];
    if (fault === "rewritten") rows[1].resetAtMs++;
    if (fault === "earlier payment") rows[1].earlierNano = "0";
    return { generation: request.generation, result: {
      ...response, ...proof, exitingAccounts: [fault === "foreign" ? "1".repeat(16) : expired],
      ...(fault === "missing" ? {} : fault === "unpaid" ? { retireLapsed: true } : { retireExpiredPayers: true }),
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it.each(["ExpiredPayers", "Subset", "Group", "vault"])("withdraws the exact pending decision on loss of %s", async (reason) => {
  await approve();
  const stale = confirm();
  act(() => {
    if (reason === "vault") vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 11 });
    else fleet.setState({ capabilities: fleet.getState().capabilities.filter((v) => v !== "billing.restricted" + reason) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(stale);
  expect(writes()).toHaveLength(0);
});

it.each(["missing", "active", "earlier", "other", "duplicate", "all"])("rejects %s paid expiry evidence before editing", async (cause) => {
  await entry(mode);
  invoke.mockImplementation(async (name, args) => {
    const reply = await invokeOrchestration(name, args);
    if (args?.request?.action?.type !== "independentPeriods") return reply;
    const value = reply as { result: { expiredPayers?: { resetAtMs: number; accountAlias: string }[] } };
    const rows = value.result.expiredPayers;
    if (rows?.length === 1) {
      if (cause === "missing") delete value.result.expiredPayers;
      if (cause === "active") rows[0].resetAtMs = Date.UTC(2097, 0, 1);
      if (cause === "earlier") rows[0].resetAtMs--;
      if (cause === "other") rows[0].accountAlias = "b".repeat(16);
      if (cause === "duplicate") rows.push(rows[0]);
      if (cause === "all") rows.unshift({ ...rows[0], accountAlias: "1".repeat(16) });
    }
    return reply;
  });
  click("expired-payer-check");
  await ready("independent-error");
  absent("expired-payers");
  absent("limited-open");
  absent("limited-subset");
  expect(calls()).toHaveLength(0);
});
