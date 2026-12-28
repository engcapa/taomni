/**
 * Local HTML tab view state. The implementation moved to
 * `src/lib/openFile/localHtmlTransferState.ts` so the close/transfer coordinator
 * can hand view state to a target window without importing component code;
 * existing component imports keep working through these re-exports.
 */
export {
  HTML_CONSOLE_LIMIT,
  HTML_ZOOM_VALUES,
  appendLocalHtmlConsole,
  clearLocalHtmlConsole,
  defaultLocalHtmlUiState,
  loadLocalHtmlUiState,
  resetLocalHtmlTabUiState,
  saveLocalHtmlUiState,
  updateLocalHtmlDevice,
} from "../../../lib/openFile/localHtmlTransferState";
export type {
  LocalHtmlConsoleEntry,
  LocalHtmlConsoleLevel,
  LocalHtmlDevice,
  LocalHtmlHistory,
  LocalHtmlTabUiState,
} from "../../../lib/openFile/localHtmlTransferState";
