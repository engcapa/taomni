import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { applyPage, billingSources, reviewPage, type PageReview, type Source } from "../../../lib/orchestration/billingInbox";
import { validPageSummary } from "../../../lib/orchestration/billingBatch";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetUsageView } from "../FleetUsageView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const generation = "browser-stub-gen-1";
const endpoint = "orchestration_billing_batch";
const fixture = "/?fleetFixture=usage-pricing&inbox=1";
const url = window.location.href;
const locale = getLocale();
const id = (name: string) => screen.getByTestId("usage-inbox-" + name);
const query = (name: string) => screen.queryByTestId("usage-inbox-" + name);
const wait = (name: string) => screen.findByTestId("usage-inbox-" + name);
const click = (name: string) => fireEvent.click(id(name));
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, args]) => args.request);

beforeEach(() => {
  window.history.replaceState({}, "", fixture);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  fleet.setState({ page: "usage", subscriptionId: "first" });
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ capabilities: ["usage-ledger", "billing.inbox"], connected: true, windowLabel: "main", generation });
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<FleetUsageView tasks={[]} />);
  expect(commands()).toHaveLength(0);
  click("open");
  expect(screen.queryByTestId("usage-billing-statement")).toBeNull();
  await wait("source");
  fireEvent.change(id("source"), { target: { value: "a".repeat(64) } });
}
async function review() {
  id("review").focus();
  click("review");
  await wait("consent");
}
async function preview() {
  const source = (await billingSources(generation)).items[0];
  const view = await reviewPage(generation, source);
  if (!view) throw new Error();
  return { source, view };
}

it("requires an explicit decision per signed page, preserves progress and never passes a file path to IPC", async () => {
  await open();
  expect(id("head")).toHaveTextContent("Last applied page · 1");
  expect(id("head")).toHaveTextContent("codex-1234567890abcdef-0000000000000002.jsonl");
  await review();
  expect(id("source")).toBeDisabled();
  expect(id("discard")).toHaveFocus();
  expect(id("page")).toHaveTextContent("Page 2");
  expect(id("page")).toHaveTextContent("c".repeat(64));
  const details = screen.getByTestId("usage-batch-summary");
  expect(details).toHaveTextContent("row-a");
  expect(details).toHaveTextContent("On hold · 1");
  expect(details).toHaveTextContent("Upward revisions USD 1.1");
  expect(id("apply")).toBeDisabled();
  click("consent");
  click("discard");
  expect(await wait("notice")).toHaveTextContent("Review discarded");
  expect(id("review")).toHaveFocus();
  expect(id("head")).toHaveTextContent("Last applied page · 1");
  expect(commands().some((r) => r.action?.type === "apply")).toBe(false);
  await review();
  expect(id("consent")).not.toBeChecked();
  click("consent");
  click("apply");
  expect(await wait("saved")).toHaveTextContent("Applied page 2");
  const apply = commands().filter((r) => r.action?.type === "apply");
  expect(apply).toHaveLength(1);
  expect(apply[0].action).toEqual({
    type: "apply", review: expect.any(String), sourceRef: "a".repeat(64), after: "b".repeat(64), confirmed: true,
  });
  expect(JSON.stringify(commands())).not.toMatch(/\.jsonl|signatureHex|statements|provider|receiptId/);
  expect(id("head")).toHaveTextContent("Last applied page · 2");
  expect(id("head")).toHaveTextContent("0000000000000003.jsonl");
  click("review");
  expect(await wait("notice")).toHaveTextContent("Later pages will wait");
  expect(query("apply")).toBeNull();
  click("close");
  expect(id("open")).toHaveFocus();
  click("open");
  await wait("source");
  fireEvent.change(id("source"), { target: { value: "a".repeat(64) } });
  expect(id("head")).toHaveTextContent("Last applied page · 2");
});

it("does not resend an uncertain page or trust equal totals with changed entries", async () => {
  window.history.replaceState({}, "", fixture + "&changedPage=1");
  await open();
  await review();
  click("consent");
  click("apply");
  expect(await wait("notice")).toHaveTextContent("Refresh account progress");
  expect(query("source")).toBeNull();
  expect(query("review")).toBeNull();
  expect(query("saved")).toBeNull();
  expect(screen.queryByTestId("usage-batch-summary")).toBeNull();
  click("refresh");
  await wait("source");
  fireEvent.change(id("source"), { target: { value: "a".repeat(64) } });
  expect(id("head")).toHaveTextContent("Last applied page · 2");
  expect(commands().filter((r) => r.action?.type === "apply")).toHaveLength(1);
});

it("hides private reviews on Vault transitions, window changes and capability revocation", async () => {
  await open();
  await review();
  click("consent");
  const submit = id("apply");
  act(() => vault.setState({ transitionPending: true }));
  expect(query("page")).toBeNull();
  expect(screen.queryByTestId("usage-batch-summary")).toBeNull();
  act(() => vault.setState({ transitionPending: false, securityEpoch: 4 }));
  expect(id("open")).toBeEnabled();
  await act(async () => { fireEvent.click(submit); });
  expect(commands().filter((r) => r.action?.type === "apply")).toHaveLength(0);
  act(() => fleet.setState({ windowLabel: "other" }));
  expect(query("open")).toBeNull();
  act(() => fleet.setState({ windowLabel: "main", capabilities: ["usage-ledger"] }));
  expect(query("open")).toBeNull();
  expect(screen.getByTestId("usage-batch-open")).toBeEnabled();
});

it("keeps an outstanding decision bound to its original source and rejects a late proposal after closing", async () => {
  const { view } = await preview();
  invoke.mockClear();
  await open();
  let resolve!: (result: PageReview) => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  click("review");
  expect(id("source")).toBeDisabled();
  expect(id("refresh")).toBeDisabled();
  expect(id("close")).toBeDisabled();
  act(() => fleet.setState({ capabilities: ["usage-ledger"] }));
  await act(async () => { resolve(view); });
  expect(query("page")).toBeNull();
  expect(commands().some((r) => r.action?.type === "apply")).toBe(false);
  expect(commands().at(-1)).toEqual({ type: "dismiss", generation, review: view.review });
});

it("keeps a single billing draft intact and allows reading the localized empty state", async () => {
  setLocale("zh-CN");
  render(<FleetUsageView tasks={[]} />);
  const input = screen.getByTestId("usage-billing-statement");
  fireEvent.change(input, { target: { value: "draft" } });
  expect(id("open")).toBeDisabled();
  fireEvent.keyDown(input, { key: "Escape" });
  invoke.mockResolvedValueOnce({ status: "sources", items: [], blocked: 0, generation });
  click("open");
  expect(await screen.findByText("当前配置没有已核验的计费账户。")).toBeVisible();
  invoke.mockResolvedValueOnce({ status: "sources", items: [], blocked: 1, generation });
  click("refresh");
  await waitFor(() => expect(screen.getByText(/有 1 个账户的进度无法核验/)).toBeVisible());
  expect(query("review")).toBeNull();
});

it("checks source identities, page continuity, statement arithmetic and all receipt details", async () => {
  const { source, view } = await preview();
  const catalog = { status: "sources", generation, items: [source], blocked: 0 };
  const list = (patch: Partial<Source>) => [{ ...source, ...patch }];
  for (const items of [[source, source], list({ issuedAtMs: -1 }), list({ sequence: "02" }), list({ sequence: "0" }),
    list({ headSha256: "0".repeat(64) }), list({ accountAlias: "bad" }), list({ sourceRef: "invalid" }),
    [{ ...source, path: "private" }], [source, { ...source, sourceRef: "d".repeat(64) }]]) {
    invoke.mockResolvedValueOnce({ ...catalog, items });
    await expect(billingSources(generation)).rejects.toThrow();
  }
  for (const next of [{ sequence: "4" }, { sequence: "1" }, { headSha256: source.headSha256 }, { issuedAtMs: 0 },
    { accountAlias: "f".repeat(16) }, { provider: "claude-code" }, { sourceRef: "e".repeat(64) }]) {
    invoke.mockResolvedValueOnce({ ...view, next: { ...view.next, ...next } });
    await expect(reviewPage(generation, source)).rejects.toThrow();
  }
  const [a, b] = view.summary.items;
  for (const patch of [{ totalNano: "0" }, { discountNano: "-1" }, { receiptId: b.receiptId }, { dispatchId: "" },
    { coveredNano: null }, { revision: "0" }, { previous: "private" }, { ceiling: { breached: true, totalNanoUsd: "0" } }]) {
    const bad = { ...view.summary, items: [{ ...a, ...patch }, b] };
    expect(validPageSummary(bad)).toBe(false);
  }
  const applied = { status: "applied", generation, before: source, next: view.next, review: view.review, summary: view.summary };
  for (const patch of [{ review: "altered" }, { before: view.next }, { next: { ...view.next, headSha256: "e".repeat(64) } },
    { summary: { ...view.summary, planId: "annual" } }, { summary: { ...view.summary, items: [b, a] } },
    { summary: { ...view.summary, items: [{ ...a, held: true }, { ...b, held: false }] } }, { token: "private" }]) {
    invoke.mockResolvedValueOnce({ ...applied, ...patch });
    await expect(applyPage(generation, source, view)).rejects.toThrow();
  }
});
