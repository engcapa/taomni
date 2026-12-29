import { afterEach, beforeEach, expect, vi } from "vitest";

/** Observe even direct calls through the shared transport, without replacing
 * the unrelated commands exercised by these tests. */
export const retiredBrowserIpc = vi.fn();

vi.mock("@tauri-apps/api/core", async original => {
  const core = await original<typeof import("@tauri-apps/api/core")>();
  const invoke: typeof core.invoke = (command, args, options) => {
    if (command.startsWith("browser_")) {
      retiredBrowserIpc(command);
      return Promise.reject(new Error(`Command ${command} not found`));
    }
    return core.invoke(command, args, options);
  };
  return { ...core, invoke };
});

beforeEach(() => { retiredBrowserIpc.mockClear(); });
afterEach(() => { expect(retiredBrowserIpc).not.toHaveBeenCalled(); });
