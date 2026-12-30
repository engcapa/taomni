import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";
import { setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";

const base = "restricted&paidLimit=1&continuation=group&paidExpiry=1&thirdPayer=1&voluntaryPayers=1";
const expired = "e".repeat(16);
const extra = "f".repeat(16);
const selection = { exitingAccounts: [expired, extra], voluntaryPayers: [extra] };

async function begin(kind?: string) {
  await entry(base + (kind ? "&mixedExits=1&expiredRoster=1&unusedLimit=" + kind : ""));
  click(kind ? "expired-roster-check" : "expired-payer-check");
  expect(await ready("expired-payers")).toHaveTextContent("3");
  expect(el("expired-payers")).toHaveTextContent(expired);
  click(kind ? "limited-mixed" : "limited-subset");
  edit("limited-end", deadline);
  edit("limited-amount", "3.000000001");
  expect(el("voluntary-payer-hint")).toHaveTextContent("Keep at least one active payer");
  expect(el("limited-exit-1")).toBeDisabled();
  expect(el("limited-exit-2")).toBeEnabled();
  expect(el("limited-exit-3")).toBeDisabled();
  click("limited-exit-2");
  expect(el("limited-exit-1")).toBeEnabled();
  expect(el("limited-exit-3")).toBeEnabled();
  click("limited-exit-3");
  expect(el("limited-exit-1")).toBeDisabled();
  expect(el("limited-review")).toBeEnabled();
}

async function approve(kind?: string) {
  await begin(kind);
  click("limited-review");
  expect(await ready("voluntary-payer-summary")).toHaveTextContent("Also leaving by choice (1) · " + extra);
  expect(el("voluntary-payer-summary")).not.toHaveTextContent(expired);
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-member-2").parentElement).toHaveTextContent("End funding");
  expect(el("limited-member-3").parentElement).toHaveTextContent("Keep its original limit");
  expect(calls()[0]).toMatchObject({ ...selection, type: kind ? "recheckExpiredRoster" : "recheckExpiredPayers",
    previousAccounts: kind ? 4 : 3 });
  for (let i = 1; i <= (kind ? 4 : 3); i++) {
    expect(el("limited-agree")).toBeDisabled();
    click("limited-member-" + i);
  }
  click("limited-agree");
  click("limited-member-3");
  expect(el("limited-apply")).toBeDisabled();
  expect(el("limited-agree")).not.toBeChecked();
  click("limited-member-3");
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const term of ["Also leaving by choice", expired, extra, "Unused amounts cannot be transferred", "3.000000001"]) {
    expect(dialog).toHaveTextContent(term);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
}

it("withdraws every optional departure with the required one and retains one current account", async () => {
  await begin();
  click("limited-exit-2");
  expect(el("limited-exit-3")).not.toBeChecked();
  expect(el("limited-exit-3")).toBeDisabled();
  expect(el("limited-review")).toBeDisabled();
  click("limited-exit-2");
  click("limited-exit-1");
  expect(el("limited-exit-3")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(el("voluntary-payer-hint")).toHaveTextContent("必须保留至少一个有效付款户");
  expect(el("limited-exit-1").parentElement).toHaveTextContent("可选");
  click("limited-review");
  await ready("limited-error");
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it.each(["", "unused", "inactive", "lapsed"])("keeps both paid classes separate from %s members throughout confirmation", async (kind) => {
  await approve(kind);
  const retire = kind === "unused" ? "retireUnused" : kind === "inactive" ? "retireInactive" : "retireLapsed";
  const proof = { ...selection, previousAccounts: kind ? 4 : 3, previousFunding: "6".repeat(64), retireExpiredPayers: true,
    ...(kind ? { combinedExit: true, [retire]: true } : {}) };
  invoke.mockImplementationOnce(async (_, { request }) => ({ generation: request.generation, result: {
    ...acknowledgement(request.action.operation), ...proof,
  } }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject(proof);
  const votes = writes()[0].consents;
  expect(votes[1]).toMatchObject({ type: "leave", accountAlias: expired, resetAtMs: Date.UTC(2020, 0, 1) });
  expect(votes[2]).toMatchObject({ type: "leave", accountAlias: extra, resetAtMs: Date.UTC(2098, 6, 1) });
  if (kind) expect(votes[3]).toMatchObject({ type: kind, original: { accountAlias: "7".repeat(16) } });
});

it.each(["capability", "lock"])("discards mixed votes after losing the original %s", async (reason) => {
  await approve("inactive");
  const stale = confirm();
  act(() => {
    if (reason === "lock") vault.setState({ transitionPending: true });
    else fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "billing.restrictedVoluntaryPayers") });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(stale);
  absent("voluntary-payer-summary");
  expect(writes()).toHaveLength(0);
});

it.each(["scanning", "review"])("refuses a substituted list while %s", async (stage) => {
  await begin();
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration<{ result: { status: string; voluntaryPayers?: string[] } }>(cmd, args);
    if (args?.request?.action?.type === "restrictedRenewal" && reply.result?.status === stage) {
      reply.result.voluntaryPayers = [expired];
    }
    return reply;
  });
  click("limited-review");
  await ready("limited-error");
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it("does not count a receipt with an omitted voluntary list as a confirmed renewal", async () => {
  await approve();
  invoke.mockImplementationOnce(async (_, { request }) => ({ generation: request.generation, result: {
    ...acknowledgement(request.action.operation), exitingAccounts: selection.exitingAccounts,
    previousAccounts: 3, previousFunding: "6".repeat(64), retireExpiredPayers: true,
  } }));
  await act(async () => { fireEvent.click(confirm()); });
  await waitFor(() => expect(writes()).toHaveLength(1));
  absent("limited-apply");
  expect(screen.queryByText(/1 approved/)).toBeNull();
});
