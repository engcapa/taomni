const runtimeCache = Symbol.for("taomni.craft.runtime");

async function readRuntime(url, signal, shared) {
  const response = await fetch(url, { signal });
  if (!response.ok) throw new Error("Could not read the signed Craft runtime.");
  return shared ? response.blob() : response.arrayBuffer();
}

export function acquireCraftRuntime(view, url, scope) {
  // The same window imports separate entry modules for its document tabs.
  // The host's scope binds the bytes to one active package version and epoch.
  const cache = scope ? (view[runtimeCache] ??= new Map()) : new Map();
  const key = `${url}#${scope ?? ""}`;
  let entry = cache.get(key);
  if (!entry) {
    const controller = new AbortController();
    entry = { controller, readers: 0, bytes: readRuntime(url, controller.signal, !!scope) };
    const loaded = entry;
    cache.set(key, loaded);
    void loaded.bytes.catch(() => {
      if (cache.get(key) === loaded) cache.delete(key);
    });
  }
  entry.readers++;
  let released = false;
  return {
    bytes: entry.bytes,
    release() {
      if (released) return;
      released = true;
      if (--entry.readers !== 0) return;
      entry.controller.abort();
      if (cache.get(key) === entry) cache.delete(key);
    },
  };
}
