import { useCallback, useEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  type AccessReceipt, type LocalHtmlAccess, grantsAccess, listenLocalHtmlAccess, readLocalHtmlAccess,
  sameAccess, saveLocalHtmlAccess,
} from "../../lib/openFile/localHtmlAccess";
import { useVaultStore } from "../../stores/vaultStore";

type Change = { field: keyof LocalHtmlAccess; value: boolean } | { field: "offline" };
interface State {
  saved?: AccessReceipt;
  draft?: Change;
  problem?: "readError" | "writeError" | "changed";
  busy?: "loading" | "saving";
  justSaved?: boolean;
}

function apply(current: LocalHtmlAccess, change: Change): LocalHtmlAccess {
  return change.field === "offline"
    ? { ...current, network: false, scripts: false }
    : { ...current, [change.field]: change.value };
}

export function useLocalHtmlAccess() {
  const t = useT();
  const locked = useVaultStore(s => s.state === "locked" || s.requiresUnlock || s.transitionPending);
  const securityEpoch = useVaultStore(s => s.securityEpoch);
  const [state, setState] = useState<State>({ busy: "loading" });
  const sequence = useRef(0);
  const writing = useRef(false);
  const pending = useRef(false);

  const current = useCallback((turn: number) => {
    const vault = useVaultStore.getState();
    return turn === sequence.current && securityEpoch === vault.securityEpoch &&
      !vault.requiresUnlock && !vault.transitionPending && vault.state !== "locked";
  }, [securityEpoch]);

  const read = useCallback(async () => {
    if (locked) return;
    if (writing.current) {
      pending.current = true;
      return;
    }
    const turn = ++sequence.current;
    setState(old => old.saved ? old : { ...old, busy: "loading" });
    try {
      const saved = await readLocalHtmlAccess();
      if (!current(turn)) return;
      setState(old => {
        if (old.draft && !sameAccess(apply(saved.access, old.draft), saved.access)) {
          return { saved, draft: old.draft, problem: old.saved?.revision === saved.revision ? "writeError" : "changed" };
        }
        return { saved, justSaved: old.saved?.revision === saved.revision && old.justSaved };
      });
    } catch {
      if (current(turn)) setState(old => ({ problem: "readError", draft: old.draft }));
    }
  }, [locked, current]);

  useEffect(() => {
    if (locked) {
      setState({});
      return;
    }
    let alive = true;
    let stop: (() => void) | undefined;
    const sync = () => { if (alive) void read(); };
    void listenLocalHtmlAccess(sync).then(dispose => {
      if (!alive) dispose();
      else stop = dispose;
    }).catch(() => { /* The focus listener will retry a missed notification. */ });
    window.addEventListener("focus", sync);
    void read();
    return () => {
      alive = false;
      ++sequence.current;
      writing.current = false;
      pending.current = false;
      stop?.();
      window.removeEventListener("focus", sync);
    };
  }, [locked, read]);

  const change = async (draft: Change) => {
    const { saved } = state;
    if (!saved || state.busy || locked || writing.current) return;
    const next = apply(saved.access, draft);
    if (sameAccess(saved.access, next)) {
      setState({ saved });
      return;
    }
    const grant = grantsAccess(saved.access, next);
    const shown = sequence.current;
    if (grant && !await confirmAppDialog({
      title: t("coreDocuments.access.grantTitle"),
      message: t(`coreDocuments.access.${draft.field}Confirm`),
      confirmLabel: t("coreDocuments.access.enable"),
      cancelLabel: t("common.cancel"),
      danger: true,
    })) return;
    if (!current(shown) || writing.current) return;
    const turn = ++sequence.current;
    writing.current = true;
    setState({ saved, busy: "saving" });
    try {
      const reply = await saveLocalHtmlAccess(saved, next, grant);
      if (!current(turn)) return;
      const stored = { revision: reply.revision, access: reply.access };
      setState(reply.accepted ? { saved: stored, justSaved: true } : { saved: stored, draft, problem: "changed" });
    } catch {
      if (current(turn)) setState({ saved, draft, problem: "writeError" });
    } finally {
      if (turn === sequence.current) {
        writing.current = false;
        if (pending.current) {
          pending.current = false;
          void read();
        }
      }
    }
  };

  return {
    ...state,
    locked,
    toggle: (field: keyof LocalHtmlAccess) => change({ field, value: !state.saved?.access[field] }),
    offline: () => change({ field: "offline" }),
    retry: () => !state.saved || !state.draft ? read() : change(state.draft),
  };
}
