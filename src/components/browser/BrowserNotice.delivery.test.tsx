import {act,cleanup,fireEvent,render,screen} from "@testing-library/react";
import {afterEach,beforeEach,expect,it} from "vitest";
import {setLocale} from "../../lib/i18n";
import {snapshotOf,webTab} from "../../lib/browser/closeTestSupport";
import {resetBrowserStoreForTests,useBrowserStore} from "../../stores/browserStore";
import {BrowserNoticeStack} from "./BrowserNotice";

beforeEach(()=>{resetBrowserStoreForTests();setLocale("en");});
afterEach(()=>{cleanup();resetBrowserStoreForTests();});
const push=()=>useBrowserStore.getState().pushNotice;
const local=(tabId:string,createdAt:number)=>({code:"local-address-scope",detailId:"local-address-scope",tabId,createdAt});
function show(navId:number) {
  const tab={...webTab("original",0),navId};
  useBrowserStore.setState({snapshot:snapshotOf([tab]),epoch:4});
}
it("shows the number of repeated passive denials for one navigation without filling the viewport",()=>{
  show(10); render(<BrowserNoticeStack/>);
  act(()=>{for(const t of [100,2300,4400,6500])push()(local("original",t));});
  expect(screen.getAllByTestId("browser-notice")).toHaveLength(1);
  const one=screen.getByTestId("browser-notice");
  expect(one).toHaveTextContent("4 requests blocked on this page");
  expect(one).toHaveTextContent(/did not have permission/);
  expect(screen.queryByTestId("browser-notice-action")).toBeNull();
  fireEvent.click(screen.getByTestId("browser-notice-dismiss"));
  expect(screen.queryByTestId("browser-notice")).toBeNull();
  act(()=>push()(local("original",9000)));
  expect(screen.getByTestId("browser-notice")).not.toHaveTextContent("4 requests");
});
it("never coalesces different committed navigation or window identities, even inside two seconds",()=>{
  show(10);const a=push()(local("original",3000));show(11);
  const b=push()(local("original",3010));expect(b).not.toBe(a);
  useBrowserStore.setState({epoch:5}); const c=push()(local("original",3020));expect(c).not.toBe(b);
});
it("keeps independent actions and targets distinct even when the display label and reference coincide",()=>{
  show(10);
  const event={code:"unsupported",detailId:"fixed-label",tabId:"original",action:"open-system",origin:"https://one.example.test",createdAt:1};
  const a=push()(event);const b=push()({...event,origin:"https://two.example.test",createdAt:2});
  const c=push()({...event,action:"open-settings",createdAt:3});
  expect(new Set([a,b,c]).size).toBe(3);expect(push()({...event,createdAt:4})).toBe(a);
  expect(useBrowserStore.getState().notices.map(n=>[n.action,n.origin])).toEqual([
    ["open-system",event.origin],["open-system","https://two.example.test"],["open-settings",event.origin],
  ]);
});
