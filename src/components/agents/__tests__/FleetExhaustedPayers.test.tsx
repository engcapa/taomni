import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";
import { setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";

const mode = "restricted&continuation=group&paidLimit=1&exhaustedPayers=1";
const alias = "e".repeat(16);
const spent = { accountAlias: alias, limitNano: "2000000000", resetAtMs: Date.UTC(2098, 6, 1) };
const source = { previousFunding: "6".repeat(64), previousAccounts: 2, exitingAccounts: [alias] };

async function review(elapsed = false) {
  await entry(mode + (elapsed ? "&paidExpiry=1&endedPayers=1" : ""));
  if (elapsed) click("ended-payer-option");
  click(elapsed ? "expired-payer-check" : "limited-recheck");
  const panel = await ready("exhausted-payers");
  expect(panel).toHaveTextContent(alias);
  expect(panel).toHaveTextContent("full USD 2 personal limit");
  expect(panel).toHaveTextContent(elapsed ? "2020-01-01" : "2098-07-01");
  absent("limited-open");
  absent("direct-open-2");
  click("limited-subset");
  expect(el("exhausted-notice")).toHaveTextContent(alias);
  edit("limited-amount", "3.000000001");
  edit("limited-end", deadline);
  expect(el("limited-exit-1")).toBeDisabled();
  expect(el("limited-exit-2")).not.toBeChecked();
  expect(el("limited-review")).toBeDisabled();
  click("limited-exit-2");
  expect(el("limited-review")).toBeEnabled();
  expect(calls()).toHaveLength(0);
}

async function approve(elapsed = false) {
  await review(elapsed);
  click("limited-review");
  expect(await ready("exhausted-summary")).toHaveTextContent(alias);
  expect(calls()[0]).toMatchObject({ ...source, type: elapsed ? "recheckExpiredPayers" : "recheckSubset" });
  expect(el("limited-member-2").parentElement).toHaveTextContent("Previous payments were USD 1");
  expect(el("limited-member-2").parentElement).toHaveTextContent("No balance carries forward");
  click("limited-member-1");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-2");
  click("limited-agree");
  click("limited-apply");
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const value of [alias, "3.000000001", "No balance carries forward", "settled USD 1"]) {
    expect(message).toHaveTextContent(value);
  }
  if (elapsed) expect(message).toHaveTextContent("No future usage is authorized");
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
}

it.each([false, true])("closes an exact debit once and only with the remaining payer (elapsed %s)", async (elapsed) => {
  await approve(elapsed);
  const row = elapsed ? { ...spent, resetAtMs: Date.UTC(2020, 0, 1) } : spent;
  const old = elapsed ? { endedPayers: [alias], retireExpiredPayers: true } : {};
  invoke.mockImplementationOnce(async (_, { request }) => ({ generation: request.generation, result: {
    ...acknowledgement(request.action.operation), ...source, ...old, exhaustedPayers: [row],
  } }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ ...source, ...old });
  expect(writes()[0].consents[1]).toMatchObject({ type: "leave", ...row, settledNano: "1000000000",
    earlierNano: "1000000000", remainingNano: "0" });
});

it("shows the reason in Chinese and requires the exact exit again after deselection", async () => {
  await review();
  act(() => setLocale("zh-CN"));
  expect(el("exhausted-notice")).toHaveTextContent("已用完");
  click("limited-exit-2");
  expect(el("limited-review")).toBeDisabled();
  expect(el("limited-exit-1")).toBeDisabled();
  expect(writes()).toHaveLength(0);
});

it.each(["vault", "capability", "subscription"])("invalidates spent-account confirmation after a %s change", async (reason) => {
  await approve();
  const prior = confirm();
  act(() => {
    if (reason === "vault") vault.setState({ transitionPending: true });
    else if (reason === "capability") fleet.setState({ capabilities: fleet.getState().capabilities.filter((name) =>
      name !== "billing.restrictedExhaustedPayers") });
    else fleet.setState({ subscriptionId: "another" });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(prior);
  absent("exhausted-summary");
  expect(writes()).toHaveLength(0);
});

it.each(["duplicate", "unpaid", "wrong-alias", "too-late", "elapsed", "noncanonical"])(
  "rejects %s historical evidence before offering renewal", async (fault) => {
    await entry(mode);
    invoke.mockImplementation(async (cmd, args) => {
      const reply = await invokeOrchestration<{ result?: { status: string; exhaustedPayers: typeof spent[] } }>(cmd, args);
      if (reply.result?.status === "compared") {
        const rows = reply.result.exhaustedPayers;
        if (fault === "duplicate") rows.push(rows[0]);
        if (fault === "unpaid") rows[0].limitNano = "2000000001";
        if (fault === "wrong-alias") rows[0].accountAlias = "7".repeat(16);
        if (fault === "too-late") rows[0].resetAtMs = Date.UTC(2100, 0, 1);
        if (fault === "elapsed") rows[0].resetAtMs = Date.UTC(2020, 0, 1);
        if (fault === "noncanonical") rows[0].limitNano = "02000000000";
      }
      return reply;
    });
    click("limited-recheck");
    await ready("independent-error");
    absent("limited-subset");
    expect(calls()).toHaveLength(0);
  },
);

it.each(["missing", "changed", "replenished"])("withholds consent on a %s zero balance", async (fault) => {
  await review();
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration<{ result?: { status: string; exhaustedPayers?: typeof spent[];
      consents: { remainingNano: string; limitNano: string }[] } }>(cmd, args);
    if (reply.result?.status === "review") {
      if (fault === "missing") delete reply.result.exhaustedPayers;
      if (fault === "changed") reply.result.exhaustedPayers![0].resetAtMs--;
      if (fault === "replenished") {
        reply.result.consents[1].remainingNano = "1";
        reply.result.consents[1].limitNano = "2000000001";
      }
    }
    return reply;
  });
  click("limited-review");
  await ready("limited-error");
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it.each([{ rows: [] }, { rows: [{ ...spent, resetAtMs: spent.resetAtMs + 1 }] }])(
  "withholds the success message when the final exhausted account differs (%j)", async ({ rows }) => {
    await approve();
    invoke.mockImplementationOnce(async (_, { request }) => ({ generation: request.generation, result: {
      ...acknowledgement(request.action.operation), ...source, exhaustedPayers: rows,
    } }));
    await act(async () => { fireEvent.click(confirm()); });
    await ready("tools-error");
    expect(writes()).toHaveLength(1);
    absent("limited-active");
  },
);
