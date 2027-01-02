import { useEffect } from "react";
import { storage, type WakeHint } from "./storage";

// Mounted owners can overlap (for example a floating note and a file
// editor). Keep the last explicitly used owner until it closes.
type Owner = { scope: NonNullable<WakeHint["scope"]>; sourceId?: string };
const owners = new Set<Owner>();
let current: Owner | undefined;
let lastUse = 0;
function visibility() { return document.hidden ? "hidden" : "visible"; }
function send(reason: WakeHint["reason"]) {
  void storage.wake(undefined, { reason, ...current, visibility: visibility() }).catch(() => {});
}
function visible() { send("window"); }

export function useStorageModule(scope: Owner["scope"], active: boolean, sourceId?: string) {
  useEffect(() => {
    if (!active) return;
    const owner = { scope, sourceId };
    owners.add(owner);
    current = owner;
    lastUse = performance.now();
    send("module");
    document.addEventListener("visibilitychange", visible);
    return () => {
      owners.delete(owner);
      if (!owners.size) document.removeEventListener("visibilitychange", visible);
      if (current === owner) {
        current = [...owners].at(-1);
        send("activity");
      }
    };
  }, [scope, active, sourceId]);

  // Record clicks and edits only. Pointer moves and re-renders are not use,
  // and ongoing typing does not send an IPC message per keystroke.
  function used() {
    const owner = [...owners].find((v) => v.sourceId === sourceId && v.scope === scope);
    if (!owner || (owner === current && performance.now() - lastUse < 2000)) return;
    current = owner;
    lastUse = performance.now();
    send("activity");
  }
  return { onClickCapture: used, onInputCapture: used };
}
