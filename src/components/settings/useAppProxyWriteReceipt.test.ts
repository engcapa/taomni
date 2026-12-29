import { act, renderHook } from "@testing-library/react";
import { expect, it } from "vitest";
import type { AppProxyConfig } from "../../lib/ipc";
import { useAppProxyWriteReceipt } from "./useAppProxyWriteReceipt";

const view: AppProxyConfig = { projectionVersion: 1, area: "application", editId: "owned",
  enabled: true, mode: "manual", kind: "http", host: "localhost", port: 32123,
  username: "", password_ref: "", session_id: "" };
it.each([undefined, { ...view, area: "web" as AppProxyConfig["area"] }, { ...view, editId: "" },
  { ...view, editId: " " },
  { ...view, projectionVersion: undefined }])("never certifies a missing, legacy or other-area save", candidate => {
  const { result } = renderHook(() => useAppProxyWriteReceipt());
  let ticket = 0;
  act(() => { ticket = result.current.begin(); });
  act(() => result.current.finish(ticket, candidate));
  expect(result.current.status).toBeNull();
});
it("does not expose a manual port for a disabled or session-based route", () => {
  const { result } = renderHook(() => useAppProxyWriteReceipt());
  for (const change of [{ enabled: false }, { mode: "session" }, { port: 0 }]) {
    let ticket = 0;
    act(() => { ticket = result.current.begin(); });
    act(() => result.current.finish(ticket, { ...view, ...change }));
    expect(result.current.status).toEqual({ state: "saved", port: undefined });
  }
});
