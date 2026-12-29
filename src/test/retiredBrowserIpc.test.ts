import { retiredBrowserIpc } from "./retiredBrowserIpc";
import { invoke } from "@tauri-apps/api/core";
import { expect, it } from "vitest";

it("detects a direct call without importing an old Browser facade", async () => {
  await expect(invoke("browser_request_open", {})).rejects.toThrow("not found");
  expect(retiredBrowserIpc).toHaveBeenCalledExactlyOnceWith("browser_request_open");
  retiredBrowserIpc.mockClear();
});
