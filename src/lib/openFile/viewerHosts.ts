/** Mounted ViewerShell instances all share one editor per canonical path.
 * Keep the last release pending until a remount in the same turn settles.
 * An offline preview closing concurrently must leave this cleanup to us.
 */
const hosts = new Map<string, Set<symbol>>();

export function hasViewerHost(key: string): boolean {
  return hosts.has(key);
}

export function attachViewerHost(key: string, onLast: () => void): () => void {
  const id = Symbol();
  const previous = hosts.get(key);
  const members = previous?.size ? previous : new Set<symbol>();
  hosts.set(key, members);
  members.add(id);
  return () => {
    if (!members.delete(id) || members.size) return;
    queueMicrotask(() => {
      if (hosts.get(key) !== members || members.size) return;
      hosts.delete(key);
      onLast();
    });
  };
}
