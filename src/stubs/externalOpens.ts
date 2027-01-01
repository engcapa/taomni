/** Browser-mode sink for the system handoff. Never launch a real browser. */
export const externalOpens: string[] = [];

export function recordExternalOpen(url: string): void {
  externalOpens.push(url);
  if (externalOpens.length > 64) externalOpens.shift();
}

declare global {
  interface Window { readonly __taomniExternalOpens?: string[] }
}

if (typeof window !== "undefined") {
  Object.defineProperty(window, "__taomniExternalOpens", {
    configurable: true,
    get: () => [...externalOpens],
  });
}
