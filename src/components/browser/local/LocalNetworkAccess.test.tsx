import {cleanup,fireEvent,render,screen,waitFor} from "@testing-library/react";
import {afterEach,beforeEach,describe,expect,it,vi} from "vitest";
import {setLocale} from "../../../lib/i18n";
import {LocalNetworkAccess} from "./LocalNetworkAccess";
const m=vi.hoisted(()=>({native:true,change:vi.fn(),subject:{leaseId:"lease",epoch:7}}));
vi.mock("../../../lib/runtime",()=>({isTauriRuntime:()=>m.native}));
vi.mock("../../../lib/ipc/browserProjects",()=>({previewNetworkOrigin:(...a:unknown[])=>m.change(...a)}));
vi.mock("../../../stores/browserStore",()=>({useBrowserStore:{getState:()=>m.subject}}));
function open(extra:{temporary?:boolean; origin?:string}={}) {
  const view=render(<LocalNetworkAccess tabId="tab" token="subject" temporary={false} {...extra}/>);
  fireEvent.click(screen.getByText("Local development access"));
  return view;
}
describe("local development origin",()=>{
  afterEach(cleanup);
  beforeEach(()=>{setLocale("en");m.change.mockReset();m.native=true;});
  it("cancellation does not create a visual grant or clear the draft",async()=>{
    m.change.mockResolvedValue(false);open();
    fireEvent.change(screen.getByTestId("html-network-origin-input"),{target:{value:"http://localhost:7442"}});
    fireEvent.click(screen.getByTestId("html-network-origin-review"));
    await waitFor(()=>expect(m.change).toHaveBeenCalledWith({leaseId:"lease",epoch:7,tabId:"tab",token:"subject"},"http://localhost:7442"));
    await waitFor(()=>expect(screen.getByTestId("html-network-origin-review")).toBeEnabled());
    expect(screen.getByTestId("html-network-origin-current")).toHaveTextContent("No local origin");
    expect(screen.getByTestId("html-network-origin-input")).toHaveValue("http://localhost:7442");
  });
  it("failure retains the original value; revoke always targets this live subject",async()=>{
    m.change.mockRejectedValue(Error("stale"));open({origin:"http://localhost:7331"});
    fireEvent.click(screen.getByTestId("html-network-origin-revoke"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Nothing was granted");
    expect(screen.getByTestId("html-network-origin-current")).toHaveTextContent("http://localhost:7331");
    expect(m.change).toHaveBeenCalledWith({leaseId:"lease",epoch:7,tabId:"tab",token:"subject"},null);
  });
  it("never allows a browser preview or temporary attachment to ask for a native grant",()=>{
    m.native=false;const v=open();
    expect(screen.getByTestId("html-network-origin-input")).toBeDisabled();
    expect(screen.getByTestId("html-network-origin-review")).toBeDisabled();
    v.rerender(<LocalNetworkAccess tabId="temp" token="subject" temporary/>);
    expect(screen.queryByTestId("html-network-origin-input")).not.toBeInTheDocument();
    expect(m.change).not.toHaveBeenCalled();
  });
});
