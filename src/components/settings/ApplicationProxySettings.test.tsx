import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ApplicationProxySettings } from "./ApplicationProxySettings";
import { useBrowserStore } from "../../stores/browserStore";
import type { BrowserBinding } from "../../lib/ipc/browserIdentity";
import type { AppProxyConfig } from "../../lib/ipc/proxy";

const ipc = vi.hoisted(() => vi.fn());
const confirm = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: ipc }));
vi.mock("../../lib/browser/closeCoordinator", async (original) => ({
  ...await original<typeof import("../../lib/browser/closeCoordinator")>(),
  requestLeaveConfirmation: confirm,
}));

const binding = (id: string, generation = "one"): BrowserBinding => ({
  windowLabel: "main", mountId: "main-mount", leaseId: "lease-" + id, epoch: 1, groupId: id,
  generation, context: { kind: "regular", contextId: id, identityId: id, generation },
});
const projection = (id: string, port = 3128): AppProxyConfig => ({
  projectionVersion: 1, area: "application", editId: id, enabled: true, mode: "manual", kind: "http",
  host: "localhost", port, username: "", password_ref: "", session_id: "",
});
let owned: AppProxyConfig;
const reads: string[] = [], preflights: string[] = [], saves: string[] = [];
function reopenAs(id: string, generation = "one", port = 4000) {
  owned = projection(id + "-" + generation, port);
  act(() => useBrowserStore.setState({ identityBinding: binding(id, generation) }));
}
async function open() {
  render(<ApplicationProxySettings testIdPrefix="owner" />);
  return screen.findByTestId("owner-port") as Promise<HTMLInputElement>;
}
const change = (port: HTMLInputElement, value: number) => {
  fireEvent.input(port, { target: { value: String(value) } });
};
beforeEach(() => {
  reads.length = preflights.length = saves.length = 0;
  owned = projection("a-one");
  useBrowserStore.setState({ identityBinding: binding("a"), identitySwitch: null });
  confirm.mockReset().mockResolvedValue(false);
  ipc.mockReset().mockImplementation(async (cmd: string, a?: { config: AppProxyConfig }) => {
    if (cmd === "get_app_proxy_config") { reads.push(owned.editId!); return { ...owned }; }
    if (cmd === "proxy_editor_options") return [];
    if (cmd === "browser_app_proxy_preflight") {
      const id = a!.config.editId!;
      preflights.push(id);
      if (id !== owned.editId) throw { detailId: "proxy-editor-stale" };
      return { token: "review", state: "needs-confirm", items: [],
        rebuildViews: ["private-view-0"], platformLeaveSupported: true };
    }
    if (cmd === "save_app_proxy_config") {
      saves.push(a!.config.editId!);
      return { ...owned, port: a!.config.port };
    }
    return null;
  });
});
afterEach(() => { cleanup(); useBrowserStore.setState({ identityBinding: null, identitySwitch: null }); });

it("reopens a still-mounted Settings editor for the newly committed identity and cancels its real impact", async () => {
  const old = await open();
  change(old, 4711); // not committed: a draft is not a portable capability
  fireEvent.change(screen.getByTestId("owner-password"), { target: { value: "dummy-unstored-test-input" } });
  reopenAs("b");
  const port = await screen.findByTestId("owner-port") as HTMLInputElement;
  await waitFor(() => expect(port).toHaveValue(4000));
  expect(reads).toEqual(["a-one", "b-one"]);
  expect(screen.getByTestId("owner-password")).toHaveValue("");
  expect(ipc.mock.calls.filter(([cmd]) => cmd === "vault_put" || cmd === "proxy_editor_stage_password")).toEqual([]);
  expect(preflights).toEqual([]);
  change(port, 4280); fireEvent.blur(port);
  await waitFor(() => expect(confirm).toHaveBeenCalledWith(expect.objectContaining({ reloadCount: 1 })));
  expect(preflights).toEqual(["b-one"]);
  await waitFor(() => expect(port).toHaveValue(4000));
  expect(saves).toEqual([]);
});

it("does not reuse an approval that resolves after its Settings owner has changed", async () => {
  let finish!: (approved: boolean) => void;
  confirm.mockImplementationOnce(() => new Promise<boolean>(resolve => { finish = resolve; }));
  const port = await open(); change(port, 4288); fireEvent.blur(port);
  await waitFor(() => expect(confirm).toHaveBeenCalledTimes(1));
  reopenAs("b"); await act(async () => { finish(true); });
  expect(reads).toEqual(["a-one", "b-one"]);
  expect(preflights).toEqual(["a-one"]); // no second preflight or write for the retired editor
  expect(saves).toEqual([]);
  expect(await screen.findByTestId("owner-port")).toHaveValue(4000);
});

it("keeps the current draft for an uncommitted/failed switch, but not across a new generation", async () => {
  const field = await open(); change(field, 4777);
  act(() => useBrowserStore.setState({ identitySwitch: { requestId: "attempt", targetIdentityId:"b" } }));
  act(() => useBrowserStore.setState({ identitySwitch:null, identityRevision:7 }));
  expect(screen.getByTestId("owner-port")).toBe(field);
  expect(field).toHaveValue(4777);
  expect(reads).toEqual(["a-one"]);
  reopenAs("a", "two");
  await waitFor(() => expect(screen.getByTestId("owner-port")).toHaveValue(4000));
  expect(reads).toEqual(["a-one", "a-two"]);
  expect(preflights).toEqual([]);
});
