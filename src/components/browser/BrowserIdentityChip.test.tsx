import {createRef} from "react";
import {render,screen} from "@testing-library/react";
import {expect,it} from "vitest";
import {BrowserIdentityChip,nameFits} from "./BrowserIdentityChip";
import type {IdentitySummary} from "../../lib/ipc/browserIdentity";
it("collapses to one avatar without a partial label and keeps its full accessible name and hit target",()=>{
 const name="Company identity with a long name";const entry:IdentitySummary={id:"one",name,avatarRef:"work",color:"blue",state:"active",isDefault:false,revision:1};const props={entry,button:createRef<HTMLButtonElement>(),open:false,activate:()=>{}};
 const el=render(<BrowserIdentityChip {...props} width={620}/>);expect(screen.getByTestId("browser-identity")).toHaveAccessibleName(new RegExp(name));expect(screen.getByTestId("browser-identity")).toHaveAttribute("data-compact","true");expect(screen.queryByTestId("browser-identity-label")).toBeNull();
 expect(nameFits(1000,420)).toBe(false);expect(nameFits(1000,74)).toBe(true);
 el.rerender(<BrowserIdentityChip {...props} width={1024}/>);expect(screen.getByTestId("browser-identity-label")).toHaveTextContent(name);el.unmount();
});
