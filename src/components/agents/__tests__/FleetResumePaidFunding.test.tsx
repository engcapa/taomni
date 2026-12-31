import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";
import { setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";

const predecessor = "6".repeat(64);
const added = "7".repeat(16);
const history = { settledNano: "1500000000", remainingNano: "2500000001", periods: 2, turns: 3 };

async function open(amount = "5.500000002", returning = "paid") {
  await entry("restricted&paidLimit=1&continuation=1&returnPayer=" + returning);
  click("limited-recheck");
  await waitFor(() => expect(el("independent-result")).toHaveTextContent(predecessor));
  click("limited-open");
  expect(el("limited-readmit")).not.toBeChecked();
  expect(el("limited-readmit-paid")).not.toBeChecked();
  edit("limited-amount", amount);
  edit("limited-end", deadline);
  click("limited-readmit");
  expect(el("limited-readmit-paid")).toBeDisabled();
  click("limited-readmit");
  expect(el("limited-readmit-paid")).toBeEnabled();
  click("limited-readmit-paid");
  expect(el("limited-readmit")).toBeDisabled();
  expect(el("limited-readmit")).not.toBeChecked();
}

async function decide() {
  await open();
  click("limited-review");
  await ready("limited-summary");
  expect(calls()[0]).toMatchObject({ type: "readmitInactive", previousAccounts: 1, previousFunding: predecessor });
  const paid = el("limited-member-2");
  expect(el("limited-member-1")).toHaveFocus();
  expect(paid).not.toBeChecked();
  const summary = ["2 periods", "3 turns", added, "1.5", "4.000000001", "Only USD 2.500000001 remains", "this period only"];
  for (const text of summary) expect(paid.parentElement).toHaveTextContent(text);
  expect(paid.parentElement).not.toHaveTextContent("c".repeat(64));
  click("limited-member-1");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-2");
  click("limited-agree");
  click("limited-member-2");
  expect(el("limited-agree")).not.toBeChecked();
  expect(el("limited-apply")).toBeDisabled();
  click("limited-member-2");
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const text of [predecessor, "5.500000002", ...summary]) expect(dialog).toHaveTextContent(text);
  expect(writes()).toHaveLength(0);
}

function reply(change?: "refund" | "alias" | "type" | "count" | "amount") {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const op = request.action.operation;
    const result = acknowledgement(op);
    result.budget.limitNano = change === "amount" ? "5500000003" : "5500000002";
    result.budget.restrictedFunding.accounts = change === "count" ? 1 : 2;
    const consents = structuredClone(op.consents);
    if (change === "type") consents[1].type = "readmit";
    if (change === "refund") consents[1].original.earlier.remainingNano = "4000000001";
    return { generation: request.generation, result: {
      ...result, previousFunding: predecessor, readmittedAccount: change === "alias" ? "d".repeat(16) : added, consents,
    } };
  });
}

it("freezes the exact historical paid amount and approves only the remaining contribution", async () => {
  await decide();
  reply();
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("2 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    readmittedAccount: added, previousFunding: predecessor,
    consents: [{ type: "continue", remainingNano: "3000000001" },
      { type: "readmitInactive", original: { accountAlias: added, earlier: history, limitNano: "4000000001" } }],
  });
  expect(writes()[0]).not.toHaveProperty("retireInactive");
});

it.each(["refund", "alias", "type", "count", "amount"] as const)("does not retry an inexact receipt for %s", async (change) => {
  await decide();
  reply(change);
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it.each(["missing", "null", "zero", "spelling", "arithmetic", "turns", "periods", "extra", "unused", "lapsed"])(
  "rejects a paid history with %s before asking for consent", async (issue) => {
    await open();
    invoke.mockImplementation(async (cmd, args) => {
      const reply = await invokeOrchestration(cmd, args) as { result?: {
        status: string; consents: { type: string; original: Record<string, unknown> }[];
      } };
      if (reply.result?.status === "review") {
        const candidate = reply.result.consents[1];
        const row = candidate.original;
        if (issue === "missing") delete row.earlier;
        if (issue === "null") row.earlier = null;
        if (issue === "zero") row.earlier = { ...history, settledNano: "0", remainingNano: "4000000001" };
        if (issue === "spelling") row.earlier = { ...history, remainingNano: "02500000001" };
        if (issue === "arithmetic") row.earlier = { ...history, remainingNano: "2500000002" };
        if (issue === "turns") row.earlier = { ...history, turns: 1024 };
        if (issue === "periods") row.earlier = { ...history, periods: 4 };
        if (issue === "extra") row.earlier = { ...history, fee: "0" };
        if (issue === "unused") candidate.type = "readmit";
        if (issue === "lapsed") row.lapsed = false;
      }
      return reply;
    });
    click("limited-review");
    expect(await ready("limited-error")).toHaveTextContent("last two approvals");
    absent("limited-apply");
    expect(writes()).toHaveLength(0);
  },
);

it("independently checks a one-nano overage even when supplied a well-formed review", async () => {
  await open();
  invoke.mockImplementation(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args) as { result?: { status: string; consents: { original: Record<string, unknown> }[] } };
    if (reply.result?.status === "review") {
      reply.result.consents[1].original.earlier = { ...history, settledNano: "1500000001", remainingNano: "2500000000" };
    }
    return reply;
  });
  click("limited-review");
  expect(await ready("limited-error")).toHaveTextContent("last two approvals");
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it("refuses the unspent case and asks again on the next review", async () => {
  await open("3", "1");
  click("limited-review");
  await ready("limited-error");
  click("limited-close");
  await waitFor(() => expect(el("limited-recheck")).toHaveFocus());
  click("limited-recheck");
  await ready("independent-result");
  click("limited-open");
  expect(el("limited-readmit-paid")).not.toBeChecked();
  expect(el("limited-readmit")).not.toBeChecked();
  expect(writes()).toHaveLength(0);
});

it("withdraws the paid-member dialog on Vault lock", async () => {
  await decide();
  await act(async () => { vault.setState({ state: "locked" }); });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it("states the historical debit and remaining balance in Chinese", async () => {
  await open();
  act(() => { setLocale("zh-CN"); });
  click("limited-review");
  const row = (await ready("limited-member-2")).parentElement;
  for (const text of ["2 期共 3 个回合", "已扣 USD 1.5", "仅余 USD 2.500000001", "不退还、不转移"]) {
    expect(row).toHaveTextContent(text);
  }
  expect(row).not.toHaveTextContent("c".repeat(64));
});
