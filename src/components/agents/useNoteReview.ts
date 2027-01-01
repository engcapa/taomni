import { useLayoutEffect, useRef, useState } from "react";
import { observeOwner } from "../../stores/observedOwner";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";

export interface NoteReviewSession<T> {
  id: number;
  target: T;
  current: () => boolean;
  close: () => void;
}

// The original permission can disappear and return before React renders.
// Retire this particular opening immediately, including its pending reads.
export function useNoteReview<T>(permitted: (target: T) => boolean) {
  const [session, setSession] = useState<NoteReviewSession<T>>();
  const active = useRef<NoteReviewSession<T> | undefined>(undefined);
  const serial = useRef(0);

  useLayoutEffect(() => {
    const stop = observeOwner(fleet.subscribe, () => {
      const previous = active.current;
      if (previous && !previous.current()) previous.close();
    });
    return () => {
      stop();
      active.current = undefined;
    };
  }, []);

  function open(target: T) {
    const available = () => !document.hidden && permitted(target);
    if (active.current || !available()) return;
    const next: NoteReviewSession<T> = {
      id: ++serial.current,
      target,
      current: () => active.current === next && available(),
      close: () => {
        if (active.current !== next) return;
        active.current = undefined;
        setSession(undefined);
      },
    };
    active.current = next;
    setSession(next);
  }

  return { session: session?.current() ? session : undefined, open };
}
