import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";

const paid = "7".repeat(16);
const unused = "9".repeat(16);
const parent = "8".repeat(64);
const amount = "5.500000002";

async function review(limit = amount) {
  await entry("restricted&paidLimit=1&continuation=1&returnPayer=all");
  click("limited-recheck");
  await ready("independent-result");
  click("limited-open");
  edit("limited-amount", limit);
  edit("limited-end", deadline);
  click("limited-readmit-group");
  click("limited-review");
  expect(await ready("limited-summary")).toHaveTextContent(limit);
}

async function reduced() {
  await review();
  click("omit-return-2");
  click("check-returns");
  expect(await ready("omitted-returns")).toHaveTextContent(unused);
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-member-2").parentElement).toHaveTextContent(paid);
  absent("limited-member-3");
  absent("omit-return-2");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-1");
  click("limited-member-2");
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  expect(dialog).toHaveTextContent("stay out of this run");
  for (const word of [amount, paid, unused, "2.500000001"]) expect(dialog).toHaveTextContent(word);
  expect(writes()).toHaveLength(0);
}

async function submit(issue?: string) {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const op = request.action.operation;
    const result = acknowledgement(op);
    result.budget.limitNano = "5500000002";
    result.budget.restrictedFunding.accounts = issue === "count" ? 3 : 2;
    return { generation: request.generation, result: { ...result, previousFunding: "6".repeat(64),
      ...(issue === "missing" ? {} : { groupReview: issue === "wrong" ? op.review : parent }),
      ...(issue === "single" ? { readmittedAccount: paid }
        : { readmittedAccounts: issue === "extra" ? [paid, unused] : [paid] }),
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it("carries both decisions, one ordered alias and unchanged individual receipts into confirmation", async () => {
  await reduced();
  const [opened, advance, choice] = calls();
  expect(opened.type).toBe("readmitGroup");
  expect(choice).toEqual({ type: "narrowReadmission", ticket: advance.ticket, review: parent, readmittedAccounts: [paid] });
  await submit();
  expect(await ready("limited-active")).toHaveTextContent("2 approved");
  expect(writes()).toHaveLength(1);
  const [op] = writes();
  expect(op).toMatchObject({
    ticket: advance.ticket, groupReview: parent, review: "e".repeat(64), readmittedAccounts: [paid],
    consents: [{ type: "continue", remainingNano: "3000000001" },
      { type: "readmitInactive", original: { accountAlias: paid, earlier: { remainingNano: "2500000001" } } }],
  });
  expect(op).not.toHaveProperty("readmittedAccount");
  expect(JSON.stringify(op)).not.toContain(unused);
});

it.each(["missing", "wrong", "single", "extra", "count"])("rejects the %s reduced-group receipt without repeating the write", async (issue) => {
  await reduced();
  await submit(issue);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it("resets all approvals on edits and prevents borrowing even one nano-dollar from omitted members", async () => {
  await review("5.500000003");
  for (const index of [1, 2, 3]) click("limited-member-" + index);
  click("limited-agree");
  expect(el("limited-apply")).toBeEnabled();
  click("omit-return-2");
  expect(el("return-capacity")).toHaveTextContent("5.500000002");
  expect(el("check-returns")).toBeDisabled();
  expect(el("limited-agree")).not.toBeChecked();
  expect(el("limited-apply")).toBeDisabled();
  absent("limited-member-1");
  click("omit-return-1");
  expect(el("return-capacity")).toHaveTextContent("3.000000001");
  expect(el("check-returns")).toBeDisabled();
  click("omit-return-2");
  expect(el("return-capacity")).toHaveTextContent("4.250000001");
  click("omit-return-1");
  for (const index of [1, 2, 3]) expect(el("limited-member-" + index)).not.toBeChecked();
  expect(el("limited-agree")).toBeDisabled();
  expect(calls()).toHaveLength(2);
});

it("requires one returning account even if the existing payer can cover the whole amount", async () => {
  await review("1");
  click("omit-return-1");
  click("omit-return-2");
  expect(el("check-returns")).toBeDisabled();
  expect(el("return-capacity")).toHaveTextContent("at least one returning account");
  click("omit-return-2");
  act(() => setLocale("zh-CN"));
  expect(el("check-returns")).toHaveTextContent("核对精简后的名单");
  click("check-returns");
  expect(await ready("omitted-returns")).toHaveTextContent(paid);
  expect(el("limited-member-2").parentElement).toHaveTextContent(unused);
  click("limited-close");
  await waitFor(() => expect(el("limited-recheck")).toHaveFocus());
  expect(calls().at(-1)).toEqual({ type: "cancel", ticket: calls()[1].ticket });
  expect(writes()).toHaveLength(0);
});

it.each(["scope", "ticket", "parent", "old", "aliases", "terms", "expiry", "balance", "proof", "generation"])(
  "rejects a mismatched %s on the second review and cancels the original ticket", async (issue) => {
    await review();
    click("omit-return-2");
    invoke.mockImplementationOnce(async (cmd, args) => {
      const response = await invokeOrchestration(cmd, args) as { generation: string; result: Record<string, unknown> & {
        consents: { original: { earlier: { remainingNano: string } }; reference: string }[];
      } };
      const r = response.result;
      if (issue === "scope") r.scopeKey = "different";
      if (issue === "ticket") r.ticket = crypto.randomUUID();
      if (issue === "parent") r.groupReview = "c".repeat(64);
      if (issue === "old") r.review = parent;
      if (issue === "aliases") r.readmittedAccounts = [unused];
      if (issue === "terms") r.terms = { limitNano: "1", resetAtMs: Date.parse(deadline) };
      if (issue === "expiry") r.validUntilMs = Date.UTC(2099, 0, 1);
      if (issue === "balance") r.consents[1].original.earlier.remainingNano = "2500000002";
      if (issue === "proof") r.consents[0].reference = "d".repeat(64);
      if (issue === "generation") response.generation = "different";
      return response;
    });
    click("check-returns");
    await ready("limited-error");
    absent("limited-member-1");
    absent("limited-apply");
    expect(calls().at(-1)).toEqual({ type: "cancel", ticket: calls()[1].ticket });
    expect(writes()).toHaveLength(0);
  },
);

it("ignores the smaller review and clears the ticket if the Vault locks before its arrival", async () => {
  await review();
  click("omit-return-2");
  let finish!: () => void;
  const hold = new Promise<void>((resolve) => { finish = resolve; });
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    await hold;
    return reply;
  });
  click("check-returns");
  absent("limited-apply");
  await act(async () => { vault.setState({ state: "locked" }); });
  await act(async () => finish());
  absent("omitted-returns");
  absent("limited-member-1");
  expect(calls()).toContainEqual({ type: "cancel", ticket: calls()[1].ticket });
  expect(writes()).toHaveLength(0);
});
