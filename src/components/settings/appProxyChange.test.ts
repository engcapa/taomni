import { describe, expect, it, vi } from "vitest";
import type { AppProxyConfig } from "../../lib/ipc/proxy";
import { isApplicationEditor, saveApplicationEdit } from "./appProxyChange";

const current: AppProxyConfig = {
  projectionVersion: 1, area: "application", editId: "original",
  enabled: false, mode: "manual", kind: "http", host: "localhost", port: 3128,
  username: "", password_ref: "", session_id: "",
};
const next = { ...current, enabled: true };
const receipt = { ...next, editId: "rotated" };
const invalid: Array<AppProxyConfig | undefined> = [
  undefined, { ...current, projectionVersion: undefined }, { ...current, area: "web" as AppProxyConfig["area"] },
  { ...current, editId: undefined }, { ...current, editId: "" }, { ...current, editId: " " },
];

describe("application proxy editor binding", () => {
  it("uses only the current Core editor and returns the authoritative rotated receipt", async () => {
    const save = vi.fn().mockResolvedValue(receipt);
    expect(await saveApplicationEdit(current, next, save)).toEqual(receipt);
    expect(save).toHaveBeenCalledExactlyOnceWith(next);
    expect(current.enabled).toBe(false);
    expect(next.editId).toBe("original");
  });

  it.each(invalid)("refuses a missing or foreign receipt %j", async value => {
    expect(isApplicationEditor(value)).toBe(false);
    const save = vi.fn().mockResolvedValue(value);
    await expect(saveApplicationEdit(current, next, save)).rejects.toThrow("proxy-editor-stale");
    expect(save).toHaveBeenCalledOnce();
  });

  it.each([...invalid.slice(1), receipt])("refuses candidate authority %j before invoking Core", async value => {
    const save = vi.fn();
    await expect(saveApplicationEdit(current, value!, save)).rejects.toThrow("proxy-editor-owner");
    expect(save).not.toHaveBeenCalled();
  });

  it("propagates the Core failure without retrying with a different editor", async () => {
    const save = vi.fn().mockRejectedValue(new Error("proxy-editor-stale"));
    await expect(saveApplicationEdit(current, next, save)).rejects.toThrow("proxy-editor-stale");
    expect(save).toHaveBeenCalledExactlyOnceWith(next);
  });
});
