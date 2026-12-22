import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { BrowserNoticeStack } from "./BrowserNotice";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";

const apply = vi.fn();
beforeEach(() => {
  resetBrowserStoreForTests();
  const source = {
    id: "source", title: "Site", kind: "web" as const, phase: "ready" as const,
    committedUrl: "https://example.org/page", pendingUrl: null, navId: 1, order: 0,
    pinned: false, canGoBack: false, canGoForward: false, zoom: 1,
  };
  useBrowserStore.setState({
    applyBrowserAction: apply,
    status: "ready",
    snapshot: { revision: 1, downloads: [], offers: [], decisions: [],
      group: { id: "g", windowLabel: "main", activeTabId: "other",
        tabs: [source, { ...source, id: "other", order: 1 }] } },
  });
});
afterEach(() => {
  cleanup();
  apply.mockReset();
  resetBrowserStoreForTests();
});

function show(action = "popup-consent") {
  useBrowserStore.getState().pushNotice({
    tabId: "source", detailId: "request", origin: "https://example.org",
    code: action === "popup-consent" ? "popup-blocked" : "external-protocol", action,
  });
  render(<BrowserNoticeStack />);
}

describe("managed browser pop-ups", () => {
  it.each([
    ["browser-popup-once", "once"],
    ["browser-popup-session", "session"],
    ["browser-popup-deny-always", "always-deny"],
    ["browser-popup-always", "always"],
    ["browser-notice-dismiss", "deny"],
  ])("answers %s once for the originating tab", async (id, decision) => {
    apply.mockResolvedValue({ accepted: true, revision: 2 });
    show();
    expect(screen.getByRole("status")).toHaveTextContent("https://example.org");
    const button = screen.getByTestId(id);
    fireEvent.click(button);
    expect(button).toHaveAttribute("aria-busy", "true");
    fireEvent.click(button);
    expect(apply).toHaveBeenCalledExactlyOnceWith({
      type: "popup.answer", request: "request", tabId: "source", decision,
    }, undefined);
    await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
  });

  it("requires a fresh confirmation per external protocol request and shows errors", async () => {
    apply.mockRejectedValue(new Error("stale request"));
    show("protocol:mailto");
    expect(screen.getByRole("status")).toHaveTextContent("mailto:");
    expect(screen.queryByTestId("browser-popup-always")).toBeNull();
    fireEvent.click(screen.getByTestId("browser-popup-once"));
    await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("expired"));
    expect(screen.queryByTestId("browser-popup-once")).toBeNull();
    fireEvent.click(screen.getByTestId("browser-notice-dismiss"));
    expect(apply).toHaveBeenCalledTimes(1);
  });

  it("drops permission prompts for closed sources", () => {
    useBrowserStore.setState({ snapshot: null });
    show();
    expect(screen.queryByRole("status")).toBeNull();
    expect(apply).not.toHaveBeenCalled();
  });
});

it("answers only the original capability and preference shown by the current foreground site",async()=>{
 const snap=useBrowserStore.getState().snapshot!;useBrowserStore.setState({snapshot:{...snap,group:{...snap.group,activeTabId:"source"}}});
 apply.mockResolvedValue({accepted:true,revision:2});show("site-permission:notifications");
 expect(screen.getByRole("status")).toHaveTextContent("https://example.org");fireEvent.click(screen.getByTestId("browser-popup-session"));
 await waitFor(()=>expect(screen.queryByRole("status")).toBeNull());expect(apply).toHaveBeenCalledExactlyOnceWith({type:"permission.answer",tabId:"source",request:"request",choice:"allow-session"},undefined);
});
it("hides a device prompt when the initiating tab is no longer active",()=>{
 show("site-permission:notifications");expect(screen.queryByRole("status")).toBeNull();expect(apply).not.toHaveBeenCalled();
});

it("reveals only the original request's masked destination on demand and keeps protocol grants separate",async()=>{
 const snapshot=useBrowserStore.getState().snapshot!;useBrowserStore.setState({snapshot:{...snapshot,group:{...snapshot.group,activeTabId:"source"}}});
 apply.mockImplementation(async a=>a.type==="protocol.details"?{accepted:true,result:{scheme:"mailto",application:"QA Mail",canRemember:true,...(a.reveal?{target:"mailto:qa@example.invalid"}:{})}}:{accepted:true});
 show("protocol:review:mailto");
 expect(await screen.findByText(/QA Mail/)).toBeVisible();expect(screen.queryByText("mailto:qa@example.invalid")).toBeNull();
 expect(screen.queryByTestId("browser-popup-always")).toBeNull();
 fireEvent.click(screen.getByTestId("browser-protocol-details"));
 expect(await screen.findByTestId("browser-protocol-target")).toHaveTextContent("mailto:qa@example.invalid");
 fireEvent.click(screen.getByTestId("browser-protocol-remember"));await waitFor(()=>expect(screen.queryByRole("status")).toBeNull());
 expect(apply.mock.calls.map(([a])=>a)).toEqual([{type:"protocol.details",tabId:"source",request:"request",reveal:false},{type:"protocol.details",tabId:"source",request:"request",reveal:true},{type:"popup.answer",tabId:"source",request:"request",decision:"always"}]);
});
it("does not offer persistent allow for an unverifiable or compound destination",async()=>{
 const snap=useBrowserStore.getState().snapshot!;useBrowserStore.setState({snapshot:{...snap,group:{...snap.group,activeTabId:"source"}}});
 apply.mockResolvedValue({accepted:true,result:{scheme:"vscode",application:null,canRemember:false}});show("protocol:review:vscode");
 await waitFor(()=>expect(screen.getByTestId("browser-protocol-details")).toBeEnabled());expect(screen.queryByTestId("browser-protocol-remember")).toBeNull();
 expect(screen.getByTestId("browser-protocol-application")).toHaveTextContent("not identified");fireEvent.click(screen.getByTestId("browser-protocol-deny-always"));
 await waitFor(()=>expect(screen.queryByRole("status")).toBeNull());expect(apply.mock.calls.at(-1)?.[0]).toEqual({type:"popup.answer",tabId:"source",request:"request",decision:"always-deny"});
});
