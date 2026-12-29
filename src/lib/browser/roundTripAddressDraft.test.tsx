import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { BrowserAddressBar } from "../../components/browser/BrowserAddressBar";
import { useBrowserStore } from "../../stores/browserStore";
import { executeBrowserCommand } from "./browserCommands";
import { resetDiscardSettlementForTests } from "./closeDiscard";
import { readyTabs, webTab } from "./closeTestSupport";

const io = vi.hoisted(() => ({ prepare: vi.fn(), ack: vi.fn(), take: vi.fn(), pending: vi.fn() }));
vi.mock("../ipc/browser", async (load) => ({
  ...await load<typeof import("../ipc/browser")>(),
  browserApply: io.prepare, browserTransferAck: io.ack, browserTransferTake: io.take, browserTransferPending: io.pending,
}));
vi.mock("../runtime", async (load) => ({ ...await load<typeof import("../runtime")>(), isTauriRuntime: () => true }));
vi.mock("../ipc/browserIdentity", async (load) => ({
  ...await load<typeof import("../ipc/browserIdentity")>(), browserIdentityDraft: vi.fn(async () => undefined),
}));

const blank = { ...webTab("blank", 4), committedUrl: null, pendingUrl: null, phase: "blank" as const };
const tabs = [...["one","two","three","four"].map((id,n) => webTab(id,n)), blank];
const text = "https://draft.example/s07";
const owner = { sourceWindow:"main", sourceGroupId:"group-main", sourceLeaseId:"original", sourceEpoch:7 };
const out = { transferId:"original-out", leaseId:"original", epoch:7 };
const back = { transferId:"separate-return", leaseId:"original", epoch:7 };
const state = () => useBrowserStore.getState();
let complete!: (accepted: boolean) => void;
beforeEach(() => {
  vi.useFakeTimers(); resetDiscardSettlementForTests();
  readyTabs(tabs, { activeTabId:blank.id, leaseId:"original", epoch:7 });
  useBrowserStore.setState({ addressDrafts:{} });
  state().setAddressDraft(blank.id,text);
  io.prepare.mockReset().mockResolvedValue({accepted:true, revision:5, result:{
    status:"committed", transferId:out.transferId, ...owner, movedTabIds:tabs.map(t=>t.id), stayTabIds:[],
  }});
  io.ack.mockReset().mockReturnValueOnce(new Promise<boolean>(resolve => { complete = resolve; }));
  io.take.mockReset();
  io.pending.mockReset().mockResolvedValue(null);
});
afterEach(() => { cleanup(); resetDiscardSettlementForTests(); vi.clearAllTimers(); vi.useRealTimers(); });

async function dispatchOriginalMove() {
  // Core's accepted ACK and the late delivery of its source-side reply are
  // separated at the IPC boundary; never issue a second move or acknowledgment.
  expect(await executeBrowserCommand("moveGroup",{ source:"tab-strip" })).toBe(true);
  expect(io.ack).toHaveBeenCalledExactlyOnceWith(out,{blank:text});
  expect(state().addressDrafts.blank).toBe(text);
}
async function deliverOriginalReturn(value: string) {
  io.take.mockResolvedValueOnce({blank:value});
  state().applyBrowserChange({kind:"address", groupId:"group-main", epoch:7, revision:5, delta:{transferId:back.transferId}});
  await vi.advanceTimersByTimeAsync(0);
  expect(io.take).toHaveBeenCalledExactlyOnceWith(back);
}
function focusOriginalBlank() {
  render(<BrowserAddressBar tab={blank}/>);
  const input=screen.getByTestId("browser-address") as HTMLInputElement;
  act(() => { input.focus(); fireEvent.click(input); });
  return input;
}

it.each([text,"https://draft.example/edited-in-detached"])(
  "shows the authenticated return in the original blank input even when the outbound ACK reply arrives last: %s", async returned => {
    await dispatchOriginalMove(); await deliverOriginalReturn(returned);
    complete(true); await vi.advanceTimersByTimeAsync(0);
    expect(focusOriginalBlank().value).toBe(returned);
    expect(io.ack).toHaveBeenCalledTimes(1);
    expect(io.prepare.mock.calls.filter(([req]) => req.action?.type === "transfer.prepare")).toHaveLength(1);
});

it.each([text,"typed-locally-after-move"])("retains a newer local edit even if it equals the old outgoing value: %s", async local => {
  await dispatchOriginalMove();
  state().setAddressDraft(blank.id,local);
  await deliverOriginalReturn("detached-value");
  complete(true);await vi.advanceTimersByTimeAsync(0);
  expect(focusOriginalBlank().value).toBe(local);
});

it("does not give a refused outbound acknowledgment precedence over a local draft", async () => {
  await dispatchOriginalMove();complete(false);await vi.advanceTimersByTimeAsync(0);
  await deliverOriginalReturn("detached-value");
  expect(focusOriginalBlank().value).toBe(text);
});

it("settles the original tab independently of unrelated writes, then accepts its normal return", async () => {
  await dispatchOriginalMove();state().setAddressDraft("two","another local tab");
  complete(true);await vi.advanceTimersByTimeAsync(0);
  expect(state().addressDrafts.blank).toBeUndefined();
  expect(state().addressDrafts.two).toBe("another local tab");
  await deliverOriginalReturn(text);expect(focusOriginalBlank().value).toBe(text);
});

it("cannot erase a replacement mount's equal-valued draft", async () => {
  await dispatchOriginalMove();
  useBrowserStore.setState({mountId:"replacement-mount",leaseId:"replacement-lease",epoch:8});
  state().setAddressDraft(blank.id,text);
  complete(true);await vi.advanceTimersByTimeAsync(0);
  expect(state().addressDrafts.blank).toBe(text);
});

it("a blur before React renders an authenticated incoming draft cannot erase that draft", async () => {
  state().setAddressDraft(blank.id,null);
  let input: HTMLInputElement | undefined;
  const stop=useBrowserStore.subscribe((next,previous) => {
    if (previous.addressDrafts.blank === undefined && next.addressDrafts.blank === text
      && input && document.activeElement === input) input.blur();
  });
  try {
    input=focusOriginalBlank();expect(input.value).toBe("");
    await act(async () => { await deliverOriginalReturn(text); });
    expect(state().addressDrafts.blank).toBe(text);
    act(() => input!.focus());
    expect(input.value).toBe(text);
  } finally { stop(); }
});

it("recovers an acknowledged return when the address notification missed the mounted main window", async () => {
  await dispatchOriginalMove();
  complete(true);
  await vi.advanceTimersByTimeAsync(0);
  expect(state().addressDrafts.blank).toBeUndefined();
  // Focus the blank first. The source has not yet acknowledged the merge.
  const input = focusOriginalBlank();
  await act(() => vi.advanceTimersByTimeAsync(0));
  expect(input.value).toBe("");
  act(() => input.blur());
  // The original source now acknowledges and closes without a delivered event.
  io.pending.mockResolvedValueOnce(back.transferId);
  io.take.mockResolvedValueOnce({ blank: text });
  act(() => input.focus());
  await act(() => vi.advanceTimersByTimeAsync(0));
  expect(input.value).toBe(text);
  expect(io.pending).toHaveBeenLastCalledWith({ leaseId: "original", epoch: 7, groupId: "group-main", tabId: "blank" });
  expect(io.take).toHaveBeenCalledExactlyOnceWith(back);
  expect(io.ack).toHaveBeenCalledTimes(1);
  expect(io.prepare.mock.calls.map(([request]) => request.action.type)).toEqual([
    "transfer.prepare", "preferences.read", "library.read",
  ]);
});

it.each(["replace", "edit", "switch"] as const)(
  "does not claim a pending receipt when the focused original changes during reconciliation (%s)", async change => {
    state().setAddressDraft(blank.id, null);
    let reply!: (id: string) => void;
    io.pending.mockReturnValueOnce(new Promise<string>(resolve => { reply = resolve; }));
    io.take.mockResolvedValue({ blank: text });
    const input = focusOriginalBlank();
    expect(io.pending).toHaveBeenCalledTimes(1);
    act(() => {
      if (change === "replace") useBrowserStore.setState({ mountId: "other", leaseId: "new", epoch: 8 });
      if (change === "switch") {
        const previous = state().snapshot!;
        useBrowserStore.setState({ snapshot: { ...previous, group: { ...previous.group, activeTabId: tabs[0].id } } });
      }
      if (change === "edit") fireEvent.change(input, { target: { value: "new input" } });
    });
    await act(async () => { reply(back.transferId); await vi.advanceTimersByTimeAsync(0); });
    expect(io.take).not.toHaveBeenCalled();
    expect(input.value).toBe(change === "edit" ? "new input" : "");
  },
);

it("keeps a local edit that arrives while Core is releasing the pending draft", async () => {
  state().setAddressDraft(blank.id, null);
  let completeTake!: (value: Record<string, string>) => void;
  io.pending.mockResolvedValueOnce(back.transferId);
  io.take.mockReturnValueOnce(new Promise<Record<string, string>>(resolve => { completeTake = resolve; }));
  const input = focusOriginalBlank();
  await act(() => vi.advanceTimersByTimeAsync(0));
  expect(io.take).toHaveBeenCalledExactlyOnceWith(back);
  state().applyBrowserChange({ kind: "address", groupId: "group-main", epoch: 7, revision: 5, delta: { transferId: back.transferId } });
  expect(io.take).toHaveBeenCalledExactlyOnceWith(back);
  fireEvent.change(input, { target: { value: "my replacement" } });
  await act(async () => { completeTake({ blank: text }); await vi.advanceTimersByTimeAsync(0); });
  expect(input.value).toBe("my replacement");
  expect(state().addressDrafts.blank).toBe("my replacement");
});
