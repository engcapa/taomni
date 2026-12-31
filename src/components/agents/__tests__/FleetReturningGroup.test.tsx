import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";

const paid = "7".repeat(16);
const unspent = "9".repeat(16);
const previous = "6".repeat(64);
const amount = "6.750000002";

async function start(value = amount, fixture = "all") {
  await entry("restricted&paidLimit=1&continuation=1&returnPayer=" + fixture);
  click("limited-recheck");
  await waitFor(() => expect(el("independent-result")).toHaveTextContent(previous));
  click("limited-open");
  edit("limited-amount", value);
  edit("limited-end", deadline);
  const group = el("limited-readmit-group");
  expect(group).not.toBeChecked();
  for (const name of ["limited-readmit", "limited-readmit-paid"]) {
    click(name);
    expect(group).toBeDisabled();
    click(name);
    expect(group).toBeEnabled();
  }
  click("limited-readmit-group");
  expect(el("limited-readmit-paid")).toBeDisabled();
  expect(el("limited-readmit")).toBeDisabled();
}

async function decide() {
  await start();
  click("limited-review");
  expect(await ready("limited-summary")).toHaveTextContent(amount);
  expect(calls()[0]).toMatchObject({ type: "readmitGroup", previousAccounts: 1, previousFunding: previous });
  expect(calls()[0]).not.toHaveProperty("readmittedAccounts");
  expect(el("limited-member-1")).toHaveFocus();
  const first = el("limited-member-2");
  const second = el("limited-member-3");
  expect(first.parentElement).toHaveTextContent(paid);
  expect(first.parentElement).toHaveTextContent("Only USD 2.500000001 remains");
  expect(second.parentElement).toHaveTextContent(unspent);
  expect(second.parentElement).toHaveTextContent("unused USD 1.25");
  expect(first).not.toBeChecked();
  expect(second).not.toBeChecked();
  for (const index of [1, 2, 3]) {
    expect(el("limited-agree")).toBeDisabled();
    click("limited-member-" + index);
  }
  click("limited-agree");
  click("limited-member-3");
  expect(el("limited-apply")).toBeDisabled();
  expect(el("limited-agree")).not.toBeChecked();
  click("limited-member-3");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const word of [amount, previous, paid, unspent, "2.500000001", "1.25"]) {
    expect(dialog).toHaveTextContent(word);
  }
  expect(writes()).toHaveLength(0);
}

async function submit(change?: string) {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.limitNano = "6750000002";
    result.budget.restrictedFunding.accounts = change === "count" ? 2 : 3;
    return { generation: request.generation, result: {
      ...result, previousFunding: previous,
      ...(change === "single" ? { readmittedAccount: paid } : { readmittedAccounts:
        change === "reversed" ? [unspent, paid] : change === "missing" ? [paid]
          : change === "duplicate" ? [paid, paid] : [paid, unspent] }),
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it("confirms each returning policy with its own remaining amount and the exact current grant", async () => {
  await decide();
  await submit();
  expect(await ready("limited-active")).toHaveTextContent("3 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    readmittedAccounts: [paid, unspent], previousFunding: previous,
    consents: [{ type: "continue", remainingNano: "3000000001" },
      { type: "readmitInactive", original: { accountAlias: paid, earlier: { remainingNano: "2500000001" } } },
      { type: "readmit", original: { accountAlias: unspent, limitNano: "1250000000" } }],
  });
  expect(writes()[0]).not.toHaveProperty("readmittedAccount");
});

it.each(["single", "reversed", "missing", "duplicate", "count"])("does not accept or replay the %s group receipt", async (issue) => {
  await decide();
  await submit(issue);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it.each(["order", "duplicate", "proof", "reference", "combined", "one", "many", "credit", "expired"])(
  "refuses a mixed list with incorrect %s before displaying any member", async (issue) => {
    await start();
    invoke.mockImplementation(async (cmd, args) => {
      const response = await invokeOrchestration(cmd, args) as { result?: {
        status: string; consents: { type: string; original: Record<string, unknown>; reference: string }[];
      } };
      if (response.result?.status === "review") {
        const items = response.result.consents;
        const [, a, b] = items;
        if (issue === "order") items.splice(1, 2, b, a);
        if (issue === "duplicate") b.original.accountAlias = a.original.accountAlias;
        if (issue === "proof") b.original.sourceReview = a.original.sourceReview;
        if (issue === "reference") b.reference = a.reference;
        if (issue === "combined") {
          a.original.earlier = { settledNano: "1500000000", remainingNano: "2500000001", periods: 2, turns: 1022 };
          b.type = "readmitInactive";
          b.original.earlier = { settledNano: "1", remainingNano: "1249999999", periods: 1, turns: 2 };
        }
        if (issue === "one") items.pop();
        if (issue === "many") items.push(b, b, b, b, b);
        if (issue === "credit") b.original.limitNano = "1249999999";
        if (issue === "expired") b.original.resetAtMs = 1;
      }
      return response;
    });
    click("limited-review");
    expect(await ready("limited-error")).toHaveTextContent("entire group");
    absent("limited-member-1");
    absent("limited-apply");
    expect(writes()).toHaveLength(0);
  },
);

it("does not accept a single previously paid candidate as a group", async () => {
  await start("2", "paid");
  click("limited-review");
  expect(await ready("limited-error")).toHaveTextContent("entire group");
  absent("limited-apply");
  click("limited-close");
  await waitFor(() => expect(el("limited-recheck")).toHaveFocus());
  expect(writes()).toHaveLength(0);
});

it("dismisses every member decision when the original Vault security epoch changes", async () => {
  await decide();
  await act(async () => { vault.setState({ state: "locked" }); });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  absent("limited-member-2");
  absent("limited-member-3");
  expect(writes()).toHaveLength(0);
});

it("shows both types of original balances in Chinese and suppresses internal proofs", async () => {
  await start();
  act(() => setLocale("zh-CN"));
  expect(el("limited-editor")).toHaveTextContent("须逐户核对余额");
  click("limited-review");
  expect((await ready("limited-member-2")).parentElement).toHaveTextContent("仅余 USD 2.500000001");
  expect(el("limited-member-3").parentElement).toHaveTextContent("1.25");
  expect(el("limited-editor")).not.toHaveTextContent("b".repeat(64));
});
