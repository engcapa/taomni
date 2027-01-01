import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = location.href;
const locale = getLocale();
const get = (id: string) => screen.getByTestId("fleet-login-" + id);
const ready = (id: string) => screen.findByTestId("fleet-login-" + id);
const absent = (id: string) => expect(screen.queryByTestId("fleet-login-" + id)).toBeNull();
const click = (id: string) => fireEvent.click(get(id));
const choose = (id: string, value: string) => fireEvent.change(get(id), { target: { value } });
const positions = () => Array.from(get("evidence-list").children, (child) => child.getAttribute("value"));
const reads = () => invoke.mock.calls.filter(([cmd, args]) => cmd === "orchestration_provider_accounts"
  && args.request.evidence).map(([, args]) => args.request.evidence);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  setLocale("en");
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(query = "responseEstimate=chain&responseWindowBatch=1") {
  window.history.replaceState({}, "", "/?fleetFixture=account-limits&accountEvidence=1&responseUsage=1"
    + "&responsesCache=split&responsesService=mixed&" + query);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  await screen.findByTestId("fleet-task-item-T-141");
  fireEvent.click(screen.getByTestId("fleet-settings-btn"));
  choose("provider", "codex");
  click("read");
  await ready("evidence-active");
  click("evidence-active");
  await ready("evidence-list");
}

describe("R2366 price windows on a single verified account page", () => {
  it("locates multiple handovers without treating a signed turn as several debits", async () => {
    await open();
    const totals = get("response-summary").textContent;
    const filter = get("window-filter") as HTMLSelectElement;
    expect(filter).toHaveAccessibleName("Price windows within the current filters");
    expect(Array.from(filter.options, (option) => option.value)).toEqual(["all", "split", "unused", "issuer", "chain"]);
    expect(filter).toHaveTextContent("Two or more issuer changes (2)");
    expect(filter.outerHTML).not.toMatch(/[a-f0-9]{16}/);
    absent("window-summary");
    filter.focus();
    choose("window-filter", "chain");
    expect(filter).toHaveFocus();
    expect(positions()).toEqual(["1", "5"]);
    expect(get("evidence-list")).toHaveTextContent("No. 5 · Turn 5555555555555555");
    const summary = get("window-summary");
    expect(summary).toHaveTextContent("Matched turns 2 · Included windows 3");
    expect(summary).toHaveTextContent("Without a log · Requests 1 · Provisional USD 0.000000251");
    expect(summary).toHaveTextContent("With logs · Requests 2 · Reference USD 0.0000003");
    expect(summary).toHaveTextContent("Turn 1 · Windows 2 · USD 0.000000251");
    expect(summary).toHaveTextContent("Turn 5 · Windows 2, 3 · USD 0.0000003");
    expect(summary).toHaveTextContent("Whole signed turns 1 · Reference USD 0.0000008 · Budget debit USD 0.000000799");
    expect(summary).toHaveTextContent("Signed difference USD -0.000000001");
    expect(get("response-summary").textContent).toBe(totals);
    choose("window-filter", "issuer");
    expect(positions()).toEqual(["1", "3", "5"]);
    expect(summary).toHaveTextContent("With logs · Requests 3 · Reference USD 0.000000551");
    expect(summary).toHaveTextContent("Whole signed turns 2 · Reference USD 0.000002111 · Budget debit USD 0.000002111");
    expect(summary).toHaveTextContent("Signed difference USD 0");
    expect(get("evidence-list")).toHaveTextContent("EUR 0.0000012");
    choose("window-filter", "unused");
    expect(positions()).toEqual(["1", "5", "6"]);
    expect(summary).toHaveTextContent("Turn 6 · Windows 2 · USD 0");
    expect(summary).toHaveTextContent("Whole signed turns 1");
    expect(summary).not.toHaveTextContent("USD 0.008");
    choose("window-filter", "split");
    expect(positions()).toEqual(["1", "3", "5", "6"]);
    expect(summary).toHaveTextContent("Matched turns 4 · Included windows 9");
    expect(summary).toHaveTextContent("With logs · Requests 7 · Reference USD 0.000003673");
    expect(summary).toHaveTextContent("Whole signed turns 2");
    choose("window-filter", "all");
    expect(positions()).toHaveLength(8);
    expect(get("evidence-list")).not.toHaveTextContent("No. 5 · Turn");
    absent("window-summary");
    expect(reads()).toHaveLength(1);
  });

  it("intersects the original credential and turn filter, retains empty choices and resets on the next page", async () => {
    await open();
    choose("window-filter", "issuer");
    choose("origin-filter", "1");
    expect(positions()).toEqual(["1"]);
    expect(get("window-filter")).toHaveTextContent("Two or more issuer changes (1)");
    expect(get("window-summary")).not.toHaveTextContent("Whole signed turns");
    choose("page-filter", "statement");
    expect(positions()).toEqual([]);
    expect(get("window-summary")).toHaveTextContent("No turns match these filters");
    expect(get("window-filter")).toHaveValue("issuer");
    expect(get("window-filter")).toHaveTextContent("Issuer change (0)");
    choose("origin-filter", "2");
    expect(positions()).toEqual(["3", "5"]);
    expect(get("origin-summary")).toHaveTextContent("Shown 2");
    expect(get("window-summary")).not.toHaveTextContent("Provisional USD");
    act(() => setLocale("zh-CN"));
    expect(get("window-filter")).toHaveAccessibleName("当前筛选范围内的计价窗口");
    expect(get("window-summary")).toHaveTextContent("第 5 轮 · 窗口 2、3");
    expect(get("evidence-list")).toHaveTextContent("第 5 轮 · 回合 5555555555555555");
    expect(get("window-summary")).toHaveTextContent("不按窗口分摊");
    expect(reads()).toHaveLength(1);
    click("evidence-next");
    await ready("evidence-list");
    expect(positions()).toEqual(["9"]);
    absent("window-filter");
    absent("window-summary");
    expect(reads()).toHaveLength(2);
  });

  it("forgets price selection on a fresh read and transient owner loss", async () => {
    await open("responseEstimate=handover");
    expect(get("window-filter")).toHaveTextContent("Issuer change (1)");
    expect(get("window-filter")).not.toHaveTextContent("Two or more issuer changes");
    choose("window-filter", "issuer");
    expect(get("window-summary")).toHaveTextContent("Provisional USD 0.000000251");
    click("evidence-active");
    expect(await ready("window-filter")).toHaveValue("all");
    absent("window-summary");
    choose("window-filter", "unused");
    act(() => {
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
    });
    absent("window-filter");
    absent("window-summary");
    expect(reads()).toHaveLength(2);
  });

  it("does not invent a window sequence when a provisional quote has no split", async () => {
    await open("responseEstimate=single");
    expect(get("response-estimate")).toHaveTextContent("USD 0");
    absent("window-filter");
    absent("window-summary");
  });
});
