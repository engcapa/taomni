import { useCallback, useEffect, useRef, useState } from "react";
import {
  type DocumentPreference,
  listenDocumentPreference,
  prepareDocumentPreference,
  saveDocumentPreference,
} from "../../lib/openFile/documentPolicy";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { useVaultStore } from "../../stores/vaultStore";

type Problem = "loadError" | "saveError" | "changed";
interface State {
  saved?: DocumentPreference;
  draft?: boolean;
  problem?: Problem;
  busy?: "loading" | "saving";
  justSaved?: boolean;
}

function refreshed(old: State, saved: DocumentPreference): State {
  const changed = saved.revision !== old.saved?.revision;
  if (old.draft !== undefined && old.draft !== saved.scripts) {
    return { saved, draft: old.draft, problem: changed ? "changed" : "saveError" };
  }
  return { saved, justSaved: !changed && old.justSaved };
}

export function useDocumentPolicy() {
  const t = useT();
  const locked = useVaultStore(s => s.state === "locked" || s.requiresUnlock || s.transitionPending);
  const securityEpoch = useVaultStore(s => s.securityEpoch);
  const [state, setState] = useState<State>({ busy: "loading" });
  const newest = useRef(state);
  newest.current = state;
  const sequence = useRef(0);
  const writing = useRef(false);
  const later = useRef(false);

  const read = useCallback(async () => {
    if (locked) return;
    if (writing.current) {
      later.current = true;
      return;
    }
    const turn = ++sequence.current;
    const current = () => turn === sequence.current && useVaultStore.getState().securityEpoch === securityEpoch;
    setState(old => old.saved ? old : { ...old, busy: "loading" });
    try {
      const saved = await prepareDocumentPreference(current);
      if (current()) setState(old => refreshed(old, saved));
    } catch {
      if (current()) setState(old => ({ problem: "loadError", draft: old.draft }));
    }
  }, [locked, securityEpoch]);

  useEffect(() => {
    let alive = true;
    let stop: (() => void) | undefined;
    const sync = () => { if (alive) void read(); };
    if (locked) {
      setState({});
      return;
    }
    void listenDocumentPreference(sync).then(dispose => {
      if (alive) stop = dispose;
      else dispose();
    }).catch(() => { /* The next focus also refreshes the receipt. */ });
    window.addEventListener("focus", sync);
    void read();
    return () => {
      alive = false;
      sequence.current += 1;
      writing.current = false;
      later.current = false;
      stop?.();
      window.removeEventListener("focus", sync);
    };
  }, [read, locked]);

  const change = async (scripts: boolean, reset = false) => {
    const saved = state.saved;
    if (!saved || locked || writing.current || state.busy) return;
    if (saved.scripts === scripts) {
      setState({ saved });
      return;
    }
    const shown = sequence.current;
    if (scripts || reset) {
      const confirmed = await confirmAppDialog({
        title: t(reset ? "coreDocuments.resetTitle" : "coreDocuments.confirmTitle"),
        message: t(reset ? "coreDocuments.resetBody" : "coreDocuments.confirmBody"),
        confirmLabel: t(reset ? "coreDocuments.reset" : "coreDocuments.confirm"),
        cancelLabel: t("common.cancel"),
        danger: scripts,
      });
      if (!confirmed) return;
    }
    if (shown !== sequence.current || saved.revision !== newest.current.saved?.revision ||
        useVaultStore.getState().securityEpoch !== securityEpoch || writing.current) return;
    const turn = ++sequence.current;
    writing.current = true;
    setState({ saved, busy: "saving" });
    try {
      const reply = await saveDocumentPreference(saved.revision, scripts, scripts);
      if (turn !== sequence.current) return;
      if (reply.accepted) setState({ saved: reply.preference, justSaved: true });
      else setState({ saved: reply.preference, draft: scripts, problem: "changed" });
    } catch {
      if (turn === sequence.current) setState({ saved, draft: scripts, problem: "saveError" });
    } finally {
      if (turn === sequence.current) {
        writing.current = false;
        if (later.current) {
          later.current = false;
          void read();
        }
      }
    }
  };

  return {
    ...state,
    locked,
    toggle: () => change(!state.saved?.scripts),
    reset: () => change(false, true),
    retry: () => state.problem === "loadError" || state.draft === undefined ? read() : change(state.draft),
  };
}
