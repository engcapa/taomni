/**
 * Re-export of the shared browser command router for component imports.
 *
 * The implementation lives in `src/lib/browser/browserCommands.ts` so shell
 * modules and browser components share one command table without importing
 * component code.
 */
export {
  BROWSER_COMMAND_IDS,
  activeCommittedUrl,
  emitBrowserUiEvent,
  executeBrowserCommand,
  normalizeBrowserCommand,
  onBrowserUiEvent,
  type BrowserCommandId,
  type BrowserCommandOptions,
  type BrowserUiEvent,
} from "../../lib/browser/browserCommands";
