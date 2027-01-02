export type MenuRequest = {
  token: number;
  document: number;
  flags: number;
  link?: string;
  x: number;
  y: number;
};

export type MenuAction = "cut" | "copy" | "paste" | "selectAll" | "openLink";
type Modifiers = { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean };

export function keyMask(e: Modifiers) {
  return Number(e.shiftKey) + 2 * Number(e.ctrlKey) + 4 * Number(e.altKey) + 8 * Number(e.metaKey);
}

export function scrollDistance(delta: number, scale: number) {
  return Math.min(65536, Math.max(-65536, -Math.round(delta * scale))) || 0;
}

// PointerEvent.detail is usually zero. CEF needs an explicit click count on
// both halves of each click, and zero exclusively for moves.
export class PointerClicks {
  private prior?: { button: number; time: number; x: number; y: number; clicks: number };

  reset() { this.prior = undefined; }

  count(action: "down" | "up" | "move", button: number, time: number, x: number, y: number) {
    if (action === "move") return 0;
    const last = this.prior;
    if (action === "up") return last?.button === button ? last.clicks : 1;
    const consecutive = last && last.button === button && last.clicks < 3 &&
      time >= last.time && time - last.time <= 500 && Math.abs(x - last.x) <= 4 && Math.abs(y - last.y) <= 4;
    const clicks = consecutive ? last.clicks + 1 : 1;
    this.prior = { button, time, x, y, clicks };
    return clicks;
  }
}

// Run only from the user's copy-link command. No reading the host clipboard.
export async function copyPageLink(doc: Document, link: string) {
  const transfer = (event: ClipboardEvent) => {
    if (!event.clipboardData) return;
    event.preventDefault();
    event.clipboardData.setData("text/plain", link);
  };
  doc.addEventListener("copy", transfer, { once: true });
  try {
    if (doc.execCommand?.("copy")) return;
  } catch {
    // A WebView may support only the modern clipboard interface.
  } finally {
    doc.removeEventListener("copy", transfer);
  }
  if (!doc.defaultView?.navigator.clipboard?.writeText) throw Error("clipboard-unavailable");
  await doc.defaultView.navigator.clipboard.writeText(link);
}
