/** A blank tab may suggest a focus destination; later user input always wins. */
export function scheduleBlankTabFocus(input: HTMLInputElement | null, focus: () => void): () => void {
  if (!input) return () => {};
  const doc = input.ownerDocument;
  const initial = doc.activeElement;
  const events = ["pointerdown", "keydown", "click"] as const;
  let interacted = false;
  const mark = () => { interacted = true; };
  const release = () => events.forEach((type) => doc.removeEventListener(type, mark, true));
  events.forEach((type) => doc.addEventListener(type, mark, true));
  const frame = requestAnimationFrame(() => {
    release();
    if (interacted || !input.isConnected) return;
    const current = doc.activeElement;
    if (current && current !== initial && current !== doc.body && current !== input) return;
    const overlays = doc.querySelectorAll('[data-taomni-context-menu], dialog[open], [role="dialog"][aria-modal="true"]');
    if (Array.from(overlays).some((node) => !node.closest('[hidden], [inert], [aria-hidden="true"]'))) return;
    focus();
  });
  return () => {
    release();
    cancelAnimationFrame(frame);
  };
}
