import type { Owner } from "../../lib/orchestration/localWorkbook";

export type FileAction = "viewer.ownerWorkbook" | "viewer.ownerWordTable" | "viewer.ownerCsvRange" | "fs.ownerFilePair";
type Release = {
  owner: Owner;
  review?: string;
  clear: (owner: Owner, review?: string) => Promise<void>;
};
export type EndReview = (release: Release, work?: Promise<void>, picker?: boolean) => void;

type State =
  | { state: "active"; action: FileAction; focus: () => void }
  | { state: "closing"; action: FileAction; waiting: boolean; picker: boolean }
  | { state: "unconfirmed"; action: FileAction; waiting: boolean; retry: () => void };

async function clear(release: Release) {
  await release.clear(release.owner, release.review);
}

// Core permits replacement within one format after local cancellation.
// An outstanding native dialog still holds the picker across all formats.
export function blockedBy(current: State | undefined, action: FileAction) {
  return !!current && (current.action !== action || current.state === "active"
    || current.waiting);
}

export function createFileReviews(id: string) {
  let current: State | undefined;
  let timeout: number | undefined;
  const listeners = new Set<() => void>();

  function publish(next?: State) {
    window.clearTimeout(timeout);
    current = next;
    for (const listener of listeners) listener();
  }

  function close(action: FileAction, release: Release, work?: Promise<void>, picker = false) {
    let attempt: State = { action, state: "closing", waiting: !!work, picker };
    publish(attempt);
    function unconfirmed() {
      if (attempt !== current || attempt.state !== "closing") return;
      attempt = {
        action, state: "unconfirmed", waiting: !!work,
        retry() {
          if (current === attempt) close(action, release, work && Promise.resolve());
        },
      };
      publish(attempt);
    }
    // A lost reply must not strand the owner. Offer an explicit retry of
    // the original clear only. Neither retries nor timeouts open a picker.
    timeout = window.setTimeout(unconfirmed, 2000);
    void Promise.all([clear(release), work]).then(() => {
      if (attempt === current) publish();
    }, unconfirmed);
  }

  function reserve(action: FileAction, focus: () => void): EndReview | undefined {
    if (blockedBy(current, action)) return;
    const ticket: State = { state: "active", action, focus };
    publish(ticket);
    return (release, work, picker) => {
      // The original scope may already have been invalidated on unmount.
      // Deliver its context-specific cleanup without reviving that scope.
      if (current === ticket) close(action, release, work, picker);
      else void clear(release).catch(() => undefined);
    };
  }

  return {
    id, reserve,
    reset: () => publish(),
    read: () => current,
    subscribe(notify: () => void) {
      listeners.add(notify);
      return () => { listeners.delete(notify); };
    },
  };
}
