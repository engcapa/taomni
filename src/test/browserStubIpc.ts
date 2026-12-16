/**
 * Test-only adapter: wires the canonical `src/lib/ipc/browser.ts` module to the
 * browser-mode IPC stub and the stub event bus for component integration tests.
 * Functions are resolved lazily so mocking `lib/ipc/browser` does not deadlock
 * when the stub itself imports the canonical IPC constant module.
 */
import { vi } from "vitest";

export async function createBrowserStubIpcModule() {
  const actual = await vi.importActual<typeof import("../lib/ipc/browser")>("../lib/ipc/browser");
  const stubCall = async (name: string, args: Record<string, unknown>) => {
    const stub = await import("../stubs/commands/browser");
    return stub.invokeBrowser(name, args);
  };
  const listenStub = async (eventName: string, handler: (payload: unknown) => void) => {
    const events = await import("../stubs/tauri-event");
    return events.listen(eventName, (event) => handler(event.payload as unknown));
  };
  return {
    ...actual,
    browserOpen: (args: Record<string, unknown>) => stubCall("browser_open", args),
    browserApply: (args: Record<string, unknown>) => stubCall("browser_apply", args),
    browserSnapshot: (leaseId: string, epoch: number) => stubCall("browser_snapshot", { leaseId, epoch }),
    browserRelease: (leaseId: string, epoch: number) => stubCall("browser_release", { leaseId, epoch }),
    browserRequestOpen: (request: unknown) => stubCall("browser_request_open", { request }),
    browserLocalGrant: (args: Record<string, unknown>) => stubCall("browser_local_grant", args),
    browserPreferencesRead: () => stubCall("browser_preferences_read", {}),
    browserPreferencesWrite: (expectedRevision: number, preferences: unknown) =>
      stubCall("browser_preferences_write", { expectedRevision, preferences }),
    browserDataClear: (options: Record<string, unknown>) => stubCall("browser_data_clear", options),
    listenBrowserChanges: (handler: (change: unknown) => void) => listenStub(actual.BROWSER_CHANGE_EVENT, handler),
    listenBrowserOpenRequests: (handler: (event: unknown) => void) => listenStub(actual.BROWSER_OPEN_REQUEST_EVENT, handler),
    listenBrowserPreferences: (handler: (event: { revision: number }) => void) =>
      listenStub(actual.BROWSER_PREFERENCES_EVENT, (payload) => handler(payload as { revision: number })),
    listenBrowserCommands: (handler: (event: { command: string; tabId?: string }) => void) =>
      listenStub(actual.BROWSER_COMMAND_EVENT, (payload) => handler(payload as { command: string; tabId?: string })),
  };
}
