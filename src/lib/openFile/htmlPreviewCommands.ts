/** WebView-local commands. A delayed unmount must never unregister a newer
 * editor. The shell only sees a callback while a main preview is actionable. */
interface HtmlPreviewCommands {
  close(): void;
  select(index: number): void;
}

let active: HtmlPreviewCommands | undefined;
const listeners = new Set<() => void>();

export function bindHtmlPreviewCommands(commands: HtmlPreviewCommands): () => void {
  active = commands;
  for (const listener of listeners) listener();
  return () => {
    if (active !== commands) return;
    active = undefined;
    for (const listener of listeners) listener();
  };
}

export function subscribeHtmlPreviewCommands(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function htmlPreviewCommands(): HtmlPreviewCommands | undefined {
  return active;
}
