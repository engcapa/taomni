import {render,screen,fireEvent,waitFor,cleanup} from "@testing-library/react";
import {beforeEach,afterEach,expect,it,vi} from "vitest";
import {LocalProjectSettings} from "./LocalProjectSettings";
const mocks=vi.hoisted(()=>({projectList:vi.fn(),projectPick:vi.fn(),projectRevoke:vi.fn(),native:vi.fn()}));
vi.mock("../../../lib/runtime",()=>({isTauriRuntime:mocks.native}));
vi.mock("../../../lib/ipc/browserProjects",()=>mocks);
afterEach(cleanup);beforeEach(()=>{vi.resetAllMocks();mocks.native.mockReturnValue(true)});
it("lists only current Core authority, requests a picker with no path and revokes the exact opaque grant",async()=>{
 mocks.projectList.mockResolvedValueOnce([]).mockResolvedValueOnce([{id:"choice-one",path:"/reviewed/R",remembered:true,since:1}]).mockResolvedValueOnce([]);
 render(<LocalProjectSettings/>);fireEvent.click(screen.getByTestId("browser-project-list"));await screen.findByTestId("browser-project-empty");
 fireEvent.click(screen.getByTestId("browser-project-add"));await screen.findByTestId("browser-project-row");expect(mocks.projectPick).toHaveBeenCalledWith(null,true);
 fireEvent.click(screen.getByTestId("browser-project-revoke"));await waitFor(()=>expect(mocks.projectRevoke).toHaveBeenCalledWith("choice-one"));await screen.findByTestId("browser-project-empty");
});
it("never presents browser preview as a native folder picker",()=>{mocks.native.mockReturnValue(false);render(<LocalProjectSettings/>);
 expect(screen.getByTestId("browser-project-add")).toBeDisabled();expect(screen.getByTestId("browser-project-unavailable")).toBeVisible();expect(mocks.projectList).not.toHaveBeenCalled()});
