import { useCallback, useEffect, useRef, useState } from "react";
import { BROWSER_PREFERENCES_CHANGED_EVENT, LEGACY_LINK_SOURCE_READY } from "../../lib/settingsNavigation";
import {
  listenWebLinkPreference,
  readWebLinkPreference,
  saveWebLinkPreference,
  type LinkChoice,
  type WebLinkPreference,
} from "../../lib/webLinks/client";

type Problem = "loadError" | "saveError" | "changed";
interface State {
  saved?: WebLinkPreference;
  retry?: LinkChoice;
  problem?: Problem;
  busy?: "loading" | "saving";
  justSaved?: boolean;
}

function refresh(previous: State, saved: WebLinkPreference): State {
  const retry = previous.retry;
  const replaced = previous.saved && previous.saved.revision !== saved.revision;
  if (retry && (retry !== saved.target || saved.warning)) {
    return { saved, retry, problem: replaced ? "changed" : previous.problem ?? "saveError" };
  }
  return { saved, justSaved: !replaced && previous.justSaved };
}

/** The displayed selection is always the last confirmed receipt. A failed
 * choice stays available for an explicit retry against the newest revision. */
export function useWebLinkPreference() {
  const [state, setState] = useState<State>({ busy: "loading" });
  const sequence = useRef(0);
  const saving = useRef(false);
  const deferredRead = useRef(false);
  const current = useRef(state);
  current.current = state;

  const read = useCallback(async () => {
    if (saving.current) {
      deferredRead.current = true;
      return;
    }
    const turn = ++sequence.current;
    setState(value => value.saved ? value : { ...value, busy: "loading" });
    try {
      const saved = await readWebLinkPreference();
      if (turn === sequence.current) setState(value => refresh(value, saved));
    } catch {
      if (turn === sequence.current) {
        setState(value => ({ saved: value.saved, retry: value.retry, problem: "loadError" }));
      }
    }
  }, []);

  useEffect(() => {
    let active = true;
    let off: (() => void) | undefined;
    const reload = () => { if (active) void read(); };
    // A later notification supersedes the initial read, never vice versa.
    void listenWebLinkPreference(reload).then(stop => {
      if (active) off = stop;
      else stop();
    }).catch(() => { /* Refresh again on window focus if events are unavailable. */ });
    const legacyReady = () => {
      const revision = current.current.saved?.revision;
      if (!revision || revision.startsWith("empty:") || revision.startsWith("legacy:")) reload();
    };
    window.addEventListener(LEGACY_LINK_SOURCE_READY, legacyReady);
    window.addEventListener(BROWSER_PREFERENCES_CHANGED_EVENT, legacyReady);
    window.addEventListener("focus", reload);
    void read();
    return () => {
      active = false;
      off?.();
      window.removeEventListener(LEGACY_LINK_SOURCE_READY, legacyReady);
      window.removeEventListener(BROWSER_PREFERENCES_CHANGED_EVENT, legacyReady);
      window.removeEventListener("focus", reload);
      sequence.current += 1;
      deferredRead.current = false;
    };
  }, [read]);

  const choose = async (choice: LinkChoice) => {
    const { saved, problem } = current.current;
    if (!saved || saving.current || problem === "loadError") return;
    if (saved.target === choice && !saved.warning) {
      setState({ saved });
      return;
    }
    const turn = ++sequence.current;
    saving.current = true;
    setState({ saved, busy: "saving" });
    try {
      const receipt = await saveWebLinkPreference(saved.revision, choice);
      if (turn !== sequence.current) return;
      if (receipt.accepted) setState({ saved: receipt.preference, justSaved: true });
      else setState({ saved: receipt.preference, retry: choice, problem: "changed" });
    } catch {
      if (turn === sequence.current) setState({ saved, retry: choice, problem: "saveError" });
    } finally {
      saving.current = false;
      if (deferredRead.current && turn === sequence.current) {
        deferredRead.current = false;
        void read();
      }
    }
  };

  const retry = () => {
    if (state.problem === "loadError" || !state.retry) void read();
    else void choose(state.retry);
  };

  const reset = async (confirm: () => Promise<boolean>) => {
    const turn = sequence.current;
    const saved = state.saved;
    if (!saved || saved.target === "ask" || saving.current || !(await confirm())) return;
    if (turn !== sequence.current || saved.revision !== current.current.saved?.revision) return;
    await choose("ask");
  };

  return { ...state, choose, retryChoice: state.retry, retry, reset };
}
