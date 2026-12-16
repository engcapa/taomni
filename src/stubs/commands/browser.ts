/**
 * Browser-mode IPC stub entry point (browser preview only).
 *
 * The implementation is split so each file stays reviewable:
 *  - `browserStubState.ts`    shared session state, QA observation, events
 *  - `browserStubEngine.ts`   navigation, page side effects, download tasks
 *  - `browserStubActions.ts`  `browser_apply` action switch
 *  - `browserStubCommands.ts` mount/open/grant/preferences commands
 */
export { invokeBrowser, resetBrowserStubTimersForTests } from "./browserStubCommands";
