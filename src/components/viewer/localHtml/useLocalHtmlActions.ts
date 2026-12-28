import { useCallback, useLayoutEffect, useRef, useState } from "react";

type ActionKind = "reload" | "network" | "save" | "workspace" | "system";
type Work = (current: () => boolean) => Promise<unknown>;
type Failure = (cause: unknown) => { message: string; retryable: boolean };

interface ActionOwner {
  documentKey: string;
  generation: number;
  session: string;
  readOnlyReason?: string | null;
  available: boolean;
}

/** Keep an async operation and any retry attached to the initiating pane.
 * A save already handed to the document store may finish there. It must not
 * reload or clear the console in a different generation of this preview.
 */
export function useLocalHtmlActions(owner: ActionOwner) {
  const [action, setAction] = useState<ActionKind | "idle">("idle");
  const [actionError, setError] = useState<{ message: string; retry?: () => void } | null>(null);
  const subject = useRef<ActionOwner | null>(null);
  const pending = useRef<{ kind: ActionKind } | null>(null);

  useLayoutEffect(() => {
    subject.current = owner;
    setAction("idle");
    setError(null);
    return () => {
      subject.current = null;
      pending.current = null;
    };
  }, [owner]);

  const runAction = useCallback(async function run(kind: ActionKind, work: Work, failure: Failure) {
    if (subject.current !== owner || !owner.available || pending.current) return;
    const attempt = { kind };
    pending.current = attempt;
    const current = () => subject.current === owner && pending.current === attempt;
    setAction(kind);
    setError(null);
    try {
      await work(current);
    } catch (cause) {
      if (!current()) return;
      const info = failure(cause);
      // Keep the existing explicit retry affordance. A retry goes through
      // every owner and policy check again, including parent consent.
      setError({ message: info.message, retry: () => void run(kind, work, failure) });
    } finally {
      if (current()) {
        pending.current = null;
        setAction("idle");
      }
    }
  }, [owner]);

  return { action, actionError, runAction };
}
