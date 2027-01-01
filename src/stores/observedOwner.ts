import { useVaultStore } from "./vaultStore";

export type Subscribe = (listener: () => void) => () => void;

// Observe loss synchronously, even when React batches the restoration.
export function observeOwner(subscribe: Subscribe, check: () => void) {
  const offFleet = subscribe(check);
  const offVault = useVaultStore.subscribe(check);
  document.addEventListener("visibilitychange", check);
  return () => {
    offFleet();
    offVault();
    document.removeEventListener("visibilitychange", check);
  };
}

// Capture authority before IPC and keep observing it until the call
// resolves. An identical later projection cannot revive a lost request.
export async function withObservedOwner<T>(
  subscribe: Subscribe, read: () => string | null, work: () => Promise<T>,
) {
  const initial = read();
  if (!initial) return null;
  let invalid = false;
  const dispose = observeOwner(subscribe, () => { if (read() !== initial) invalid = true; });
  try {
    const result = await work();
    return !invalid && read() === initial ? result : null;
  } finally {
    dispose();
  }
}

export function ownedRequest<T extends { requestId?: string }>(
  subscribe: Subscribe, read: () => string | null, prefix: string, send: (requestId: string) => Promise<T>,
) {
  return withObservedOwner(subscribe, read, async () => {
    const requestId = prefix + crypto.randomUUID();
    const reply = await send(requestId);
    return reply?.requestId === requestId ? reply : null;
  });
}
