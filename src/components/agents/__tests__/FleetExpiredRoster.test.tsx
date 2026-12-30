import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";
import { setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";

const base = "restricted&paidLimit=1&continuation=group&paidExpiry=1&mixedExits=1&expiredRoster=1&unusedLimit=";
const proof = { previousAccounts: 3, previousFunding: "6".repeat(64), exitingAccounts: ["e".repeat(16)],
  combinedExit: true, retireExpiredPayers: true };

async function compare(kind: string) {
  await entry(base + kind);
  click("expired-roster-check");
  expect(await ready("expired-payers")).toHaveTextContent("2 accounts paid this period");
  expect(el("expired-payers")).toHaveTextContent("Personal limits expired for 1");
  expect(el("expired-payers")).toHaveTextContent(proof.exitingAccounts[0]);
  expect(el("unused-evidence")).toHaveTextContent("7".repeat(16));
  absent("limited-subset");
  absent("limited-open");
  expect(el("limited-mixed")).toHaveTextContent("both groups");
  click("limited-mixed");
  expect(el("limited-amount")).toHaveFocus();
  edit("limited-end", deadline);
  edit("limited-amount", "3.000000001");
  expect(el("limited-exit-1")).toBeDisabled();
  expect(el("limited-exit-2")).not.toBeChecked();
  expect(el("limited-review")).toBeDisabled();
  expect(el("mixed-scope")).toHaveTextContent("other 1");
  click("limited-exit-2");
}

async function approve(kind: string) {
  await compare(kind);
  click("limited-review");
  expect(await ready("limited-reduced")).toHaveTextContent("Of 3 original accounts, 1 had no closing payment");
  expect(calls()[0]).toMatchObject({ type: "recheckExpiredRoster", retire: kind,
    previousAccounts: 3, exitingAccounts: proof.exitingAccounts });
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-member-2").parentElement).toHaveTextContent("End funding");
  expect(el("limited-member-3").parentElement).toHaveTextContent("7".repeat(16));
  click("limited-member-2");
  click("limited-member-3");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-1");
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const value of [proof.previousFunding, proof.exitingAccounts[0], "7".repeat(16),
    "1 will leave and 1 will continue", "3.000000001"]) expect(dialog).toHaveTextContent(value);
}

it.each(["unused", "inactive", "lapsed"])("requires the original %s decision and complete expiry list in the receipt", async (kind) => {
  await approve(kind);
  const flag = kind === "lapsed" ? "retireLapsed" : kind === "inactive" ? "retireInactive" : "retireUnused";
  invoke.mockImplementationOnce(async (_, { request }) => ({ generation: request.generation, result: {
    ...acknowledgement(request.action.operation), ...proof, [flag]: true,
  } }));
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("1 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ ...proof, [flag]: true, consents: [
    { type: "continue", accountAlias: "1".repeat(16) },
    { type: "leave", accountAlias: "e".repeat(16), settledNano: "1000000000" },
    { type: kind, original: { accountAlias: "7".repeat(16) } },
  ] });
});

it("withdraws an incomplete selection and keeps both groups out of available capacity", async () => {
  await compare("lapsed");
  click("limited-exit-2");
  expect(el("limited-review")).toBeDisabled();
  click("limited-exit-2");
  edit("limited-amount", "3.000000002");
  click("limited-review");
  await ready("limited-error");
  expect(writes()).toHaveLength(0);
  absent("limited-apply");
});

it.each(["ExpiredRoster", "ExpiredPayers", "Lapsed", "Mixed", "vault"])("revokes the combined decision on loss of %s", async (reason) => {
  await approve("lapsed");
  const stale = confirm();
  act(() => {
    if (reason === "vault") vault.setState({ state: "locked", requiresUnlock: true, securityEpoch: 15 });
    else fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "billing.restricted" + reason) });
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull());
  fireEvent.click(stale);
  absent("limited-apply");
  absent("expired-payers");
  expect(writes()).toHaveLength(0);
});

it.each(["mixed", "expired", "prior", "paid", "alias"])("rejects an incomplete or crossed %s receipt after confirmation", async (cause) => {
  await approve("inactive");
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result: Record<string, unknown> = { ...acknowledgement(request.action.operation), ...proof, retireInactive: true };
    if (cause === "mixed") delete result.combinedExit;
    if (cause === "expired") delete result.retireExpiredPayers;
    if (cause === "prior") delete result.retireInactive;
    if (cause === "paid") result.exitingAccounts = ["7".repeat(16)];
    if (cause === "alias") result.previousAccounts = 2;
    return { generation: request.generation, result };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  expect(writes()).toHaveLength(1);
  absent("limited-active");
});

it.each(["missing", "identity", "class", "expired", "marker"])("rejects %s evidence before presenting either group", async (cause) => {
  await entry(base + "lapsed");
  invoke.mockImplementation(async (name, args) => {
    const reply = await invokeOrchestration(name, args);
    if (args?.request?.action?.type !== "independentPeriods") return reply;
    const { result } = reply as { result: { lapsedAccounts?: { accountAlias: string }[];
      inactiveAccounts?: unknown; expiredRoster?: boolean; expiredPayers?: unknown } };
    if (result.lapsedAccounts) {
      if (cause === "missing") delete result.lapsedAccounts;
      else if (cause === "identity") result.lapsedAccounts[0].accountAlias = "e".repeat(16);
      else if (cause === "class") result.inactiveAccounts = result.lapsedAccounts;
      else if (cause === "expired") delete result.expiredPayers;
      else result.expiredRoster = false;
    }
    return reply;
  });
  click("expired-roster-check");
  await ready("independent-error");
  absent("limited-mixed");
  absent("unused-evidence");
  absent("expired-payers");
});

it("returns keyboard focus to the exact roster selector without preparing another renewal", async () => {
  await entry(base + "unused");
  click("expired-roster-check");
  await ready("expired-payers");
  act(() => setLocale("zh-CN"));
  expect(el("expired-payers")).toHaveTextContent("本期有 2 个账户付款");
  expect(el("limited-mixed")).toHaveTextContent("核对两组账户后续订");
  fireEvent.keyDown(el("limited-mixed"), { key: "Escape", isComposing: true });
  expect(el("limited-mixed")).toBeEnabled();
  fireEvent.keyDown(el("limited-mixed"), { key: "Escape" });
  expect(el("expired-roster-check")).toHaveFocus();
  expect(calls()).toHaveLength(0);
});
