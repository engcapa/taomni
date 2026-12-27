import { describe, expect, it } from "vitest";
import { isBrowserOpenResponse } from "./apiContracts";
describe("the existing remote browser response",()=>{
 const ordinary={ok:true,url:"https://example.test/",window_id:"tauri:mobile-remote-browser",title:"Dedicated browser",screen_capture_enabled:false};
 it("distinguishes a supported or unavailable native store from an older unreported one",()=>{
  expect(isBrowserOpenResponse(ordinary)).toBe(true);
  for(const persistent_sites of [true,false])expect(isBrowserOpenResponse({...ordinary,persistent_sites})).toBe(true);
  for(const persistent_sites of ["true",1,{},null])expect(isBrowserOpenResponse({...ordinary,persistent_sites})).toBe(false);
 });
});
