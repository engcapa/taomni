import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setLocale } from "../../lib/i18n";
import { BrowserProxyEditor } from "./BrowserProxyEditor";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const target = { identityId: "home", hostInstance: "host", revision: 2,
  review: { applicationRevision: "ab", policyRevision: 1, routeRevision: 3, tabs: 1, downloads: 0 } };
const view = { projectionVersion: 1, area: "browser", enabled: true, editId: "b".repeat(32),
  mode: "manual", host: "local.test", port: 8080, kind: "http", hasUsername: true, hasPassword: true,
  // A legacy/malformed response must never be copied into fields or sent back during editing.
  username: "unexpected-account", password_ref: "unexpected-secret", session_id: "unexpected-session" };
const stamp = "d".repeat(64);
const option = { id: "opaque", name: "Server", host: "session.test", port: 8081 };
const handle = (cmd: string, args: { request: { operation: { op: string } } }) => {
  if (cmd === "vault_status") return { state: "unlocked" };
  if (cmd !== "core_browser_page") throw Error("Unexpected application proxy change");
  const { operation } = args.request;
  switch (operation.op) {
    case "open": return view;
    case "options": return [option];
    case "stage": return "temporary-change";
    case "discard":
    case "close": return null;
    case "prepare": return { network: { mode: "manual", ...option, kind: "http" }, stamp };
    case "test": return "OK (1ms)";
    case "save": return { saved: true };
    default: throw Error("Unexpected independent proxy operation");
  }
};
const operations = (op: string) => invoke.mock.calls.filter(([, args]) =>
  args?.request?.operation?.op === op).map(([, args]) => args.request);
const button = (control: string) => screen.getByTestId("bv2-bound-" + control);

beforeEach(() => {
  setLocale("en");
  invoke.mockReset().mockImplementation(async (...args: Parameters<typeof handle>) => handle(...args));
});
afterEach(cleanup);

it("keeps the edit local, shows the resolved session and does not commit a cancelled review", async () => {
  const close = vi.fn();
  const review = vi.fn().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  render(<BrowserProxyEditor target={target} name="Home" review={review} close={close}/>);
  await screen.findByTestId("bv2-bound-host");
  expect(button("cancel")).toHaveFocus();
  expect(button("username")).toHaveValue("");
  expect(button("password")).toHaveValue("");
  expect(screen.queryByTestId("bv2-bound-save-as-session")).toBeNull();
  fireEvent.click(button("mode-session"));
  await screen.findByText("Server (session.test:8081)");
  fireEvent.change(button("session"), { target: { value: "opaque" } });
  fireEvent.click(button("save"));
  await waitFor(() => expect(review).toHaveBeenCalledWith("HTTP · session.test · 8081", expect.any(AbortSignal)));
  expect(operations("save")).toEqual([]);
  expect(close).not.toHaveBeenCalled();
  expect(button("session")).toHaveValue("opaque");
  fireEvent.click(button("save"));
  await waitFor(() => expect(close).toHaveBeenCalledWith(true));
  expect(operations("save")).toMatchObject([{ target, operation: { edit: {
    sessionChange: "opaque", editId: view.editId, mode: "session",
  }, stamp } }]);
  expect(JSON.stringify(invoke.mock.calls)).not.toMatch(/unexpected-/);
});

it("tests a draft without granting a route and clears a staged password when the endpoint changes", async () => {
  const close = vi.fn();
  render(<BrowserProxyEditor target={target} name="Home" review={vi.fn()} close={close}/>);
  await screen.findByTestId("bv2-bound-host");
  fireEvent.change(button("password"), { target: { value: "fixture-input" } });
  expect(button("save")).toBeDisabled();
  fireEvent.click(button("test"));
  await waitFor(() => expect(operations("discard")).toHaveLength(1));
  expect(operations("test")).toMatchObject([{ operation: { edit: { passwordChange: "temporary-change" } } }]);
  expect(JSON.stringify(operations("test"))).not.toContain("fixture-input");
  expect(operations("prepare")).toHaveLength(0);
  fireEvent.click(button("password-store"));
  await waitFor(() => expect(button("password")).toHaveValue(""));
  expect(button("save")).toBeEnabled();
  fireEvent.change(button("host"), { target: { value: "changed.test" } });
  fireEvent.click(button("test"));
  await waitFor(() => expect(operations("test")).toHaveLength(2));
  await waitFor(() => expect(operations("discard")).toHaveLength(2));
  expect(operations("discard")[1].operation).toMatchObject({ change: "temporary-change" });
  expect(operations("test")[1].operation.edit).toMatchObject({ host: "changed.test", passwordChange: "" });
  fireEvent.click(button("cancel"));
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));
  expect(close).toHaveBeenCalledWith(false);
  expect(operations("save")).toHaveLength(0);
});

it("retires the owner if the original identity closes during endpoint review", async () => {
  let finish!: (value: boolean) => void;
  const review = vi.fn(() => new Promise<boolean>(resolve => { finish = resolve; }));
  const close = vi.fn();
  const ui = render(<BrowserProxyEditor target={target} name="Home" review={review} close={close}/>);
  await screen.findByTestId("bv2-bound-host");
  fireEvent.click(button("save"));
  await waitFor(() => expect(review).toHaveBeenCalledOnce());
  ui.unmount();
  await act(async () => finish(true));
  expect(operations("close")).toMatchObject([{ target }]);
  expect(operations("save")).toHaveLength(0);
  expect(close).not.toHaveBeenCalled();
});

it("does not publish a test receipt from the old instance after the identity changes", async () => {
  let receipt!: () => void;
  invoke.mockImplementation(async (...args: Parameters<typeof handle>) => args[1]?.request.operation.op === "test"
    ? new Promise(resolve => { receipt = () => resolve("OK (9123ms)"); }) : handle(...args));
  const ui = render(<BrowserProxyEditor target={target} name="Home" review={vi.fn()} close={vi.fn()}/>);
  await screen.findByTestId("bv2-bound-host");
  fireEvent.click(button("test"));
  await waitFor(() => expect(operations("test")).toHaveLength(1));
  ui.rerender(<BrowserProxyEditor target={{ ...target, identityId: "work" }}
    name="Work" review={vi.fn()} close={vi.fn()}/>);
  await waitFor(() => expect(operations("open")).toHaveLength(2));
  await act(async () => receipt());
  expect(screen.queryByText(/9123/)).toBeNull();
  expect(operations("close")[0].target.identityId).toBe("home");
});
