import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { BrowserError, BrowserTab } from "../../lib/ipc/browser";
import { setLocale } from "../../lib/i18n";
import { BrowserErrorView } from "./BrowserErrorView";

function failedTab(retry: BrowserTab["retry"], error: BrowserError): BrowserTab {
  return {
    id: "tab-1",
    kind: "web",
    order: 0,
    pinned: false,
    title: "Checkout",
    committedUrl: null,
    pendingUrl: "https://example.org/checkout",
    navId: 2,
    phase: "failed",
    canGoBack: false,
    canGoForward: false,
    zoom: 1,
    error,
    retry,
  };
}

afterEach(() => {
  cleanup();
  document.body.innerHTML = "";
});

describe("BrowserErrorView retry method gating", () => {

  it("offers retry for a known-GET retry target", () => {
    setLocale("en");
    const retry = vi.fn();
    render(
      <BrowserErrorView
        tab={failedTab(
          { url: "https://example.org/a", method: "GET", replayable: true },
          { code: "TIMEOUT", retryable: true, detailId: "timeout" },
        )}
        retryAllowed
        onRetry={retry}
        onBack={() => {}}
        onHome={() => {}}
      />,
    );
    fireEvent.click(screen.getByTestId("browser-retry"));
    expect(retry).toHaveBeenCalledOnce();
    expect(screen.queryByTestId("browser-retry-blocked")).toBeNull();
  });

  it("hides retry for a POST target and tells the user to return to origin", () => {
    setLocale("en");
    render(
      <BrowserErrorView
        tab={failedTab(
          { url: "https://example.org/checkout", method: "POST", replayable: false },
          { code: "PROXY_FAILED", retryable: true, detailId: "route-restart" },
        )}
        retryAllowed={false}
        onRetry={() => {}}
        onBack={() => {}}
        onHome={() => {}}
      />,
    );
    expect(screen.queryByTestId("browser-retry")).toBeNull();
    expect(screen.getByTestId("browser-retry-blocked")).toHaveTextContent(
      "return to the original page and submit again",
    );
    expect(screen.getByTestId("browser-error-details")).toHaveTextContent(
      "Retry blocked: original request method POST",
    );
  });

  it("hides retry for an engine-unknown method target", () => {
    setLocale("en");
    render(
      <BrowserErrorView
        tab={failedTab(
          { url: "https://example.org/unknown", replayable: false },
          { code: "UNAVAILABLE", retryable: true, detailId: "network" },
        )}
        retryAllowed={false}
        onRetry={() => {}}
        onBack={() => {}}
        onHome={() => {}}
      />,
    );
    expect(screen.queryByTestId("browser-retry")).toBeNull();
    expect(screen.getByTestId("browser-retry-blocked")).toHaveTextContent(
      "return to the original page and submit again",
    );
    expect(screen.getByTestId("browser-error-details")).toHaveTextContent(
      "Retry blocked: original request method unknown",
    );
  });
});

it("shows the rejected origin and presented certificate, never the preceding page or secret URL parameters; a retry still verifies TLS",()=>{
  setLocale("en");const retry=vi.fn(),sys=vi.fn();
  const u="https://rejected.example/hidden-path?token=sensitive#private";
  const tab={...failedTab({url:u,method:"GET",replayable:true},{code:"TLS_FAILED",retryable:false,detailId:"cert-expired",certificate:{subject:"Fixture subject",issuer:"Fixture issuer"}}),pendingUrl:u,committedUrl:"https://previous.example/"};
  render(<BrowserErrorView tab={tab} onRetry={retry} onHome={()=>{}} onBack={()=>{}} onOpenSystem={sys}/>);
  expect(screen.getByTestId("browser-failed-origin")).toHaveTextContent(/^https:\/\/rejected.example$/);
  fireEvent.click(screen.getByText("Certificate and system trust"));
  expect(screen.getByTestId("browser-tls-guidance")).toHaveTextContent("has expired");
  expect(screen.getByTestId("browser-tls-guidance")).toHaveTextContent("Fixture issuer");
  expect(document.body.textContent).not.toMatch(/previous\.example|hidden-path|sensitive|#private/);
  expect(sys).not.toHaveBeenCalled();fireEvent.click(screen.getByTestId("browser-retry"));expect(retry).toHaveBeenCalledOnce();
  cleanup();
});
it("does not republish the preceding URL after an unbound or non-GET failure, and never offers external recovery for a blocked proxy",()=>{
  setLocale("en");
  for(const [url,method,error] of [[null,"GET","TLS_FAILED"],["https://x.test","POST","TLS_FAILED"],["http://x.test","GET","TLS_FAILED"],["https://x.test","GET","PROXY_FAILED"]] as const){
    const tab={...failedTab({url:url??"https://previous.example",method,replayable:method==="GET"},{code:error,retryable:false}),pendingUrl:url,committedUrl:"https://previous.example"};
    const v=render(<BrowserErrorView tab={tab} onRetry={()=>{}} onHome={()=>{}} onBack={()=>{}} onOpenSystem={()=>{}}/>);
    expect(screen.queryByTestId("browser-error-open-system")).toBeNull();
    expect(document.body.textContent).not.toContain("previous.example");v.unmount();
  }
});

it("a missing sandbox never silently loads, cancellation remains blocked, and only an explicit retry follows a real approval",async()=>{
  setLocale("en");const review=vi.fn().mockResolvedValueOnce(false).mockResolvedValueOnce(true),retry=vi.fn();
  const u="https://fixture.test/";
  const tab={...failedTab({url:u,method:"GET",replayable:true},{code:"POLICY_DENIED",retryable:true,detailId:"sandbox-consent-required"}),pendingUrl:u};
  const v=render(<BrowserErrorView tab={tab} onSandbox={review} onRetry={retry} onBack={()=>{}} onHome={()=>{}}/>);
  expect(screen.queryByTestId("browser-retry")).toBeNull();
  fireEvent.click(screen.getByTestId("browser-sandbox-review-open"));
  expect(await screen.findByText("Still blocked. No page was loaded.")).toBeVisible();
  expect(screen.queryByTestId("browser-retry")).toBeNull();
  fireEvent.click(screen.getByTestId("browser-sandbox-review-open"));const button=await screen.findByTestId("browser-retry");
  expect(retry).not.toHaveBeenCalled();fireEvent.click(button);expect(retry).toHaveBeenCalledOnce();v.unmount();
});

it("never offers consent, a replay or an external handoff when the protected process failed to start", () => {
  setLocale("en");
  const onHome=vi.fn(), onRetry=vi.fn(), onOpenSystem=vi.fn(), onSandbox=vi.fn();
  render(<BrowserErrorView tab={failedTab({url:"https://example.test/",method:"GET",replayable:true},
    {code:"UNAVAILABLE",detailId:"sandbox-launch-unverified",retryable:true})}
    retryAllowed onRetry={onRetry} onBack={()=>{}} onHome={onHome} onOpenSystem={onOpenSystem} onSandbox={onSandbox}/>);
  expect(screen.getByTestId("browser-error-hint")).toHaveTextContent(/No website was loaded/);
  expect(screen.queryByTestId("browser-retry")).toBeNull();
  expect(screen.queryByTestId("browser-sandbox-review")).toBeNull();
  expect(screen.queryByTestId("browser-error-open-system")).toBeNull();
  fireEvent.click(screen.getByTestId("browser-error-home"));
  expect(onHome).toHaveBeenCalledOnce();
  expect(onRetry).not.toHaveBeenCalled(); expect(onOpenSystem).not.toHaveBeenCalled();expect(onSandbox).not.toHaveBeenCalled();
});

it.each([
  ["sandbox-launch-host-denied", "host-denied", /operating system denied/i],
  ["sandbox-launch-display-unavailable", "display-unavailable", /display session/i],
] as const)("reports the observed protected startup boundary without offering a way around it: %s", (detailId, cause, message) => {
  setLocale("en");
  const retry = vi.fn(), external = vi.fn(), approve = vi.fn(), home = vi.fn();
  render(<BrowserErrorView tab={failedTab({url:"https://example.test/",method:"GET",replayable:true},
    {code:"UNAVAILABLE",detailId,retryable:true})}
    retryAllowed onRetry={retry} onBack={()=>{}} onHome={home} onOpenSystem={external} onSandbox={approve}/>);
  const hint = screen.getByTestId("browser-error-hint");
  expect(hint).toHaveAttribute("data-sandbox-state", "sandboxLaunchUnverified");
  expect(hint).toHaveAttribute("data-sandbox-cause", cause);
  expect(hint).toHaveTextContent(message);
  for (const id of ["browser-retry", "browser-sandbox-review", "browser-error-open-system"]) expect(screen.queryByTestId(id)).toBeNull();
  fireEvent.click(screen.getByTestId("browser-error-home"));
  expect(home).toHaveBeenCalledOnce();
  expect(retry).not.toHaveBeenCalled(); expect(external).not.toHaveBeenCalled(); expect(approve).not.toHaveBeenCalled();
});

it.each([
  ["en", "blocked this local HTTP page"],
  ["zh-CN", "已阻止此本机 HTTP 页面"],
] as const)("explains an unverified loopback proxy route in %s", (locale, message) => {
  setLocale(locale);
  const tab = failedTab(undefined, {
    code: "PROXY_FAILED",
    retryable: true,
    detailId: "proxy-loopback-unverified",
  });
  render(<BrowserErrorView tab={tab} retryAllowed={false}
    onRetry={() => {}} onBack={() => {}} onHome={() => {}} />);
  expect(screen.getByTestId("browser-error-hint")).toHaveTextContent(message);
  expect(screen.getByTestId("browser-error-proxy-settings")).toBeEnabled();
});
