import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { publicProfile, publicProfiles } from "../../lib/orchestration/localPlan";
import {
  liveName, verifyProfileChange, type ProfileAudience, type ProfileGrant, type ProfileReceipt, type Withdrawal,
} from "../../lib/orchestration/publicProfileWire";
import { useProfileAccess, type ProfileSessionProps } from "./useProfileAccess";

export type NameAction = "list" | "next" | "preview" | "discard" | "start" | "refresh" | "withdraw";
export type NameNotice = "owner" | "failed" | "changed" | "discarded" | "unknown";

interface NameRoute {
  capability: typeof publicProfile | typeof publicProfiles;
  history: (audience: ProfileAudience) => Promise<ProfileReceipt[]>;
  dismiss: (audience: ProfileAudience, review?: string) => Promise<void>;
  withdraw: (audience: ProfileAudience, id: string) => Promise<Withdrawal>;
}

export function usePublicNameHistory(props: ProfileSessionProps, route: NameRoute, reset: () => void) {
  const { generation, subscriptionId, task } = props;
  const [binding] = useState<ProfileAudience>(() => ({
    generation, subscriptionId, taskId: task.id, dispatchId: task.activeDispatchId ?? null,
    context: crypto.randomUUID(), runId: task.runId, agentId: task.agentId,
  }));
  const [history, setHistory] = useState<ProfileReceipt[]>();
  const [busy, setBusy] = useState<NameAction>();
  const [notice, setNotice] = useState<NameNotice>();
  const active = history?.find((row) => row.dispatchId === binding.dispatchId && liveName(row));
  const mounted = useRef(false);
  const sequence = useRef(0);
  const pending = useRef<NameAction | undefined>(undefined);
  const sent = useRef<number | undefined>(undefined);
  const held = useRef<string | undefined>(undefined);

  function release() {
    if (held.current && !sent.current && pending.current !== "discard") {
      void route.dismiss(binding, held.current).catch(() => undefined);
    }
    held.current = undefined;
  }

  const access = useProfileAccess(props, route.capability, () => {
    sequence.current++;
    release();
    reset();
    setHistory(undefined);
    if (!sent.current) {
      pending.current = undefined;
      setBusy(undefined);
    }
    setNotice(sent.current ? "unknown" : "owner");
  });

  function current(ticket: number, sharing = false) {
    return mounted.current && sequence.current === ticket && access(sharing);
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      sequence.current++;
      release();
      pending.current = undefined;
    };
  }, [binding]);

  useEffect(() => {
    const ticket = ++sequence.current;
    if (!current(ticket)) return;
    void route.history(binding).then((rows) => {
      if (current(ticket)) setHistory(rows);
    }, () => {
      if (current(ticket)) setNotice("failed");
    });
  }, [binding]);

  function begin(action: NameAction) {
    const sharing = action === "list" || action === "next" || action === "preview" || action === "start";
    if (pending.current || !current(sequence.current, sharing) || (sharing && (!history || active))) return;
    if (action === "withdraw" && (!active || active.state === "cancelling")) return;
    pending.current = action;
    setBusy(action);
    setNotice(undefined);
    return ++sequence.current;
  }

  async function readback(ticket: number, grant?: ProfileGrant) {
    if (!current(ticket)) return false;
    let withdrawal: Withdrawal | undefined;
    if (pending.current === "withdraw" && active) {
      sent.current = ticket;
      withdrawal = await route.withdraw(binding, active.operationId);
      if (!current(ticket)) return false;
    }
    const records = await route.history(binding);
    if (!current(ticket)) return false;
    if (grant) verifyProfileChange(binding, history, records, { grant });
    if (withdrawal && active) verifyProfileChange(binding, history, records, { withdrawal, original: active });
    setHistory(records);
    return true;
  }

  function fail(ticket: number) {
    if (!current(ticket)) return;
    if (pending.current === "preview" && !held.current) {
      // A malformed review may still exist in Core under this panel's context.
      void route.dismiss(binding).catch(() => undefined);
    }
    release();
    const refresh = !!sent.current || pending.current === "refresh";
    if (refresh) setHistory(undefined);
    setNotice(sent.current ? "unknown"
      : pending.current === "start" || pending.current === "preview" ? "changed" : "failed");
    return refresh;
  }

  function finish(ticket: number) {
    if (!mounted.current || (sequence.current !== ticket && sent.current !== ticket)) return;
    sent.current = undefined;
    pending.current = undefined;
    setBusy(undefined);
  }

  return { binding, busy, notice, setNotice, history, active, held, sent, pending, access, current,
    begin, readback, fail, finish };
}
