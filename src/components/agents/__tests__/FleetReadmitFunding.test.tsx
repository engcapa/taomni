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
const mode = "restricted&paidLimit=1&continuation=1&returnPayer=1";

async function open(amount = "3.000000001", fixture = mode) {
  await entry(fixture);
  click("limited-recheck");
  await waitFor(() => expect(el("independent-result")).toHaveTextContent(predecessor));
  click("limited-open");
  expect(el("limited-readmit")).not.toBeChecked();
  edit("limited-amount", amount);
  edit("limited-end", deadline);
  click("limited-readmit");
}

async function choose() {
  await open();
  click("limited-review");
  await ready("limited-summary");
  expect(calls()[0]).toMatchObject({ type: "readmitUnused", previousAccounts: 1, previousFunding: predecessor });
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-member-1").parentElement).toHaveTextContent("Only USD 3.000000001 remains");
  const extra = el("limited-member-2");
  expect(extra.parentElement).toHaveTextContent(added);
  expect(extra.parentElement).toHaveTextContent("unused USD 4.000000001");
  expect(extra).not.toBeChecked();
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
  for (const word of [predecessor, added, "4.000000001", "3.000000001", "this period only"]) {
    expect(dialog).toHaveTextContent(word);
  }
}

function reply(problem?: string) {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.restrictedFunding.accounts = problem === "size" ? 1 : 2;
    return { generation: request.generation, result: {
      ...result, previousFunding: predecessor,
      ...(problem === "missing" ? {} : { readmittedAccount: problem === "alias" ? "e".repeat(16) : added }),
    } };
  });
}

it("binds the new approval to one former account and retains the paying account's history", async () => {
  await choose();
  reply();
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("2 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    readmittedAccount: added, previousFunding: predecessor,
    consents: [{ type: "continue", remainingNano: "3000000001" },
      { type: "readmit", original: { accountAlias: added, sourceReview: "c".repeat(64), limitNano: "4000000001" } }],
  });
  expect(writes()[0]).not.toHaveProperty("retireUnused");
});

it.each(["missing", "size", "alias"])("rejects a substituted %s in the committed receipt without retry", async (problem) => {
  await choose();
  reply(problem);
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it.each(["kept", "source", "provider", "expired", "null", "earlier", "reference", "extra", "wrong type"])(
  "refuses the %s candidate before displaying a new confirmation", async (reason) => {
    await open();
    invoke.mockImplementation(async (cmd, args) => {
      const result = await invokeOrchestration(cmd, args) as { result?: {
        status: string; consents: { original: Record<string, unknown>; type: string; reference: string; accountAlias: string }[];
      } };
      const r = result.result;
      if (r?.status === "review") {
        const [kept, candidate] = r.consents;
        if (reason === "kept") candidate.original.accountAlias = kept.accountAlias;
        if (reason === "source") candidate.original.sourceReview = predecessor;
        if (reason === "provider") candidate.original.provider = "fake";
        if (reason === "expired") candidate.original.resetAtMs = 1;
        if (reason === "null") candidate.original.limitNano = null;
        if (reason === "earlier") candidate.original.earlier = {};
        if (reason === "reference") candidate.reference = kept.reference;
        if (reason === "extra") r.consents.push(candidate);
        if (reason === "wrong type") candidate.type = "unused";
      }
      return result;
    });
    click("limited-review");
    expect(await ready("limited-error")).toHaveTextContent("last two approvals");
    absent("limited-apply");
    expect(writes()).toHaveLength(0);
  },
);

it("checks the sum of exact remaining amounts and gives focus back without retaining the choice", async () => {
  await open("7.000000003");
  click("limited-review");
  await ready("limited-error");
  click("limited-close");
  await waitFor(() => expect(el("limited-recheck")).toHaveFocus());
  click("limited-recheck");
  await waitFor(() => expect(el("independent-result")).toHaveTextContent(predecessor));
  click("limited-open");
  expect(el("limited-readmit")).not.toBeChecked();
  expect(writes()).toHaveLength(0);
});

it("lets two current payers and one returning account be reviewed without a simultaneous exit", async () => {
  await open("9.000000003", mode.replace("continuation=1", "continuation=group"));
  click("limited-review");
  await ready("limited-summary");
  expect(calls()[0]).toMatchObject({ type: "readmitUnused", previousAccounts: 2 });
  expect(el("limited-member-3").parentElement).toHaveTextContent(added);
  absent("limited-selection");
  click("limited-close");
  await waitFor(() => expect(calls().at(-1)?.type).toBe("cancel"));
  expect(writes()).toHaveLength(0);
});

it("does not submit a pending dialog after the original Vault session locks", async () => {
  await choose();
  await act(async () => { vault.setState({ state: "locked" }); });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});

it("describes the unused limit and account in Chinese without exposing a proof or path", async () => {
  await open();
  act(() => { setLocale("zh-CN"); });
  click("limited-review");
  const detail = (await ready("limited-member-2")).parentElement;
  expect(detail).toHaveTextContent("仅在下期重新出资");
  expect(detail).toHaveTextContent(added);
  expect(detail).not.toHaveTextContent("c".repeat(64));
});
