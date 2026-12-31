import type { SessionConfig } from "../../lib/ipc";
import { publicBookmark, loopback, type CopyReview, type CopySource, type CopyResult } from "../../lib/orchestration/libraryCopy";
import { useSessionStore } from "../../stores/sessionStore";

type Library = ReturnType<typeof useSessionStore.getState>;

function selected(state: Library): SessionConfig | undefined {
  const [id] = state.selectedSessionIds;
  if (state.loading || state.loadError || !id || id !== state.selectedSessionId || state.selectedSessionIds.length !== 1) return;
  const matching = state.sessions.filter((item) => item.id === id);
  return matching.length === 1 ? matching[0] : undefined;
}

export function currentBookmark() {
  return publicBookmark(selected(useSessionStore.getState()));
}

export function sameBookmark(original: CopySource) {
  const row = currentBookmark();
  return row && row.sessionId === original.sessionId && row.label === original.label
    && row.port === original.port && row.createdAt === original.createdAt;
}

// Observe every change, including selection A → B → A in one render.
export function watchBookmark(original: CopySource, onChange: () => void) {
  return useSessionStore.subscribe((state, old) => {
    if (selected(state) !== selected(old) || !sameBookmark(original)) onChange();
  });
}

// A verified result contains all fields of the new session. Publish only
// this new, inert row to the normal in-window library. Never reread every
// configuration, switch selection, start a connection, or replace an edit.
export function publishBookmark(review: CopyReview, result: CopyResult) {
  const { choice } = review;
  const { receipt } = result;
  const at = Math.floor(receipt.issuedAtMs / 1000);
  const row: SessionConfig = {
    id: receipt.copyId, name: "Dev · " + choice.label, host: loopback(choice.selected.port),
    session_type: "Browser", port: 0, group_path: null, username: null, auth_method: "None",
    options_json: '{"disableAiWrite":true}', created_at: at, updated_at: at, last_connected_at: null, sort_order: 0,
  };
  let added = false;
  useSessionStore.setState((state) => {
    if (!sameBookmark(choice.selected) || state.sessions.some((s) =>
      s.id === row.id || s.name.toLowerCase() === row.name.toLowerCase())) return state;
    // Match the library's ORDER BY sort_order, name for this ASCII-suffix
    // name without reordering any existing rows or folders.
    const index = state.sessions.findIndex((s) => s.sort_order > 0 || (s.sort_order === 0 && s.name > row.name));
    const sessions = state.sessions.slice();
    sessions.splice(index < 0 ? sessions.length : index, 0, row);
    added = true;
    return { sessions };
  });
  return added;
}
