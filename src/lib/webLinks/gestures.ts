/** Window-local replay protection shared by Core web-link entry points.
 * Only validated, frozen intents enter this map. No URLs are persisted.
 */
export const LINK_DEDUPE_WINDOW_MS = 300;
export const REQUEST_DEDUPE_WINDOW_MS = 1_500;

interface Intent {
  href: string;
  source: string;
  target?: string;
  moduleId?: string;
}

interface Entry<T> {
  fingerprint: string;
  promise: Promise<T>;
  timer?: ReturnType<typeof setTimeout>;
}

export class LinkGestures<T extends { ok: boolean; deduplicated?: boolean; handled?: string }> {
  private readonly entries = new Map<string, Entry<T>>();

  clear(): void {
    for (const entry of this.entries.values()) {
      if (entry.timer !== undefined) clearTimeout(entry.timer);
    }
    this.entries.clear();
  }

  async run(
    intent: Intent,
    suppliedId: string,
    execute: () => Promise<T>,
    conflict: () => T,
    failure: (error: unknown) => T,
  ): Promise<T> {
    const fingerprint = JSON.stringify([
      intent.moduleId ?? null, intent.source, intent.target ?? "default", intent.href,
    ]);
    const key = suppliedId ? `id:${suppliedId}` : fingerprint;
    const previous = this.entries.get(key);
    if (previous) {
      // The same ID cannot authorize another target, surface or module.
      // A mismatched request never waits for or observes the first receipt.
      if (previous.fingerprint !== fingerprint) return conflict();
      const shared = await previous.promise;
      return { ...shared, deduplicated: true };
    }

    // Install before starting a provider that might synchronously re-enter.
    let finish!: (result: T) => void;
    const entry: Entry<T> = {
      fingerprint,
      promise: new Promise<T>((resolve) => { finish = resolve; }),
    };
    this.entries.set(key, entry);
    let result: T;
    try {
      result = await execute();
    } catch (error) {
      result = failure(error);
    }
    finish(result);
    if (this.entries.get(key) !== entry) return result;
    if (result.ok && result.handled !== "cancel") {
      entry.timer = setTimeout(() => {
        if (this.entries.get(key) === entry) this.entries.delete(key);
      }, suppliedId ? REQUEST_DEDUPE_WINDOW_MS : LINK_DEDUPE_WINDOW_MS);
    } else {
      // An explicit retry may immediately reuse a failed or cancelled ID.
      this.entries.delete(key);
    }
    return result;
  }
}
