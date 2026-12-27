import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { BrowserModulePermissions } from "./BrowserModulePermissions";
import type { IdentityDirectorySnapshot, ModuleAccessRow } from "../../lib/ipc/browserIdentity";
const api = vi.hoisted(() => vi.fn());
vi.mock("../../lib/ipc/browserIdentity", () => ({ browserModuleGrants: api }));
const directory = {
  identities: [
    { id: "idn-a", name: "Work" },
    { id: "idn-b", name: "Personal" },
  ],
} as IdentityDirectorySnapshot;
const make = (id: string): ModuleAccessRow => ({
  grant: {
    key: { module: "taomni-plugin-mail", capability: "mail.attachment-preview", identity: id },
    versionAtGrant: "1.0",
    grantedAt: 0,
  },
  scope: "persistent",
});
beforeEach(() => api.mockReset());
afterEach(cleanup);
it("looks up grants only on open and removes exactly the chosen module, capability and identity", async () => {
  const a = make("idn-a"),
    b = make("idn-b");
  api.mockResolvedValueOnce([a, b]).mockResolvedValueOnce([b]);
  render(<BrowserModulePermissions directory={directory} />);
  expect(api).not.toHaveBeenCalled();
  fireEvent.click(screen.getByTestId("browser-module-permissions"));
  await waitFor(() => expect(screen.getAllByTestId("browser-module-grant-row")).toHaveLength(2));
  expect(screen.getAllByTestId("browser-module-grant-row")[0]).toHaveTextContent("Work");
  fireEvent.click(screen.getAllByTestId("browser-module-grant-revoke")[0]);
  await waitFor(() => expect(screen.getAllByTestId("browser-module-grant-row")).toHaveLength(1));
  expect(api).toHaveBeenLastCalledWith(a.grant.key);
  expect(screen.getByTestId("browser-module-grant-row")).toHaveTextContent("Personal");
});
it("does not report a successful revoke on failure and allows retry", async () => {
  const a = make("idn-a");
  api.mockResolvedValueOnce([a]).mockRejectedValueOnce(new Error("busy")).mockResolvedValueOnce([a]);
  render(<BrowserModulePermissions directory={directory} />);
  fireEvent.click(screen.getByTestId("browser-module-permissions"));
  fireEvent.click(await screen.findByTestId("browser-module-grant-revoke"));
  const alert = await screen.findByRole("alert");
  expect(screen.getByTestId("browser-module-grant-row")).toBeVisible();
  fireEvent.click(alert.querySelector("button")!);
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  expect(screen.getByTestId("browser-module-grant-row")).toHaveTextContent("Work");
});

it("refreshes the open list after deletion and ignores a previous directory read", async () => {
  let resolve!: (rows: ModuleAccessRow[]) => void;
  api
    .mockReturnValueOnce(
      new Promise<ModuleAccessRow[]>((done) => {
        resolve = done;
      }),
    )
    .mockResolvedValueOnce([make("idn-b")]);
  const view = render(<BrowserModulePermissions directory={{ ...directory, revision: 1 }} />);
  fireEvent.click(screen.getByTestId("browser-module-permissions"));
  view.rerender(
    <BrowserModulePermissions
      directory={{ ...directory, revision: 2, identities: directory.identities.slice(1) }}
    />,
  );
  expect(await screen.findByTestId("browser-module-grant-row")).toHaveTextContent("Personal");
  await act(async () => resolve([make("idn-a"), make("idn-b")]));
  expect(screen.getByTestId("browser-module-grant-row")).toHaveTextContent("Personal");
});
