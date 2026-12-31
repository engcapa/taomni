export const pages = ["", "taomni.qa/notes", "taomni.qa/reading"];
export const width = 800;
export const height = 500;

export function destination(input: string): number {
  const value = input.trim().toLowerCase();
  return pages.findIndex((page, index) => index > 0 &&
    (page === value || page.slice(page.indexOf("/") + 1) === value));
}

export function pairing(value: string) {
  const match = /^([1-9]\d{3,4})\.([a-f0-9]{64})$/.exec(value);
  if (!match || Number(match[1]) < 1024 || Number(match[1]) > 65535) return null;
  return { port: Number(match[1]), token: match[2] };
}

export type Tab = { id: number; page: number; flags: number; storage?: "pending" | "private" };
export type Snapshot = { tabs: Tab[]; active: number; canAdd: boolean };
type Sender = (packet: ArrayBuffer) => void;
type Paint = (bytes: Uint8ClampedArray | null) => void;

function packet(action: string, id: number, epoch: number, detail = 0, x = 0, y = 0) {
  const view = new DataView(new ArrayBuffer(12));
  view.setUint8(0, action.charCodeAt(0));
  view.setUint8(1, id);
  view.setUint16(2, x, true);
  view.setUint16(4, y, true);
  view.setUint16(6, detail, true);
  view.setUint32(8, epoch, true);
  return view.buffer;
}

export class SurfaceChannel {
  private tabs: Tab[] = [];
  private active = 0;
  private epoch = 1;
  private highest = 0;
  private readonly unconfirmed = new Set<number>();
  private hidden = false;
  private started = false;
  private readonly send: Sender;
  private readonly paint: Paint;
  private readonly update: (snapshot: Snapshot) => void;

  constructor(send: Sender, paint: Paint, update: (snapshot: Snapshot) => void) {
    this.send = send;
    this.paint = paint;
    this.update = update;
  }

  private publish() {
    this.update({ tabs: this.tabs, active: this.active, canAdd: this.tabs.length < 8 && this.highest < 255 });
  }

  open(isolated = false) {
    if (!this.started || this.tabs.length >= 8 || this.highest >= 255) return;
    const id = ++this.highest;
    if (isolated) this.unconfirmed.add(id);
    this.tabs = [...this.tabs, { id, page: 0, flags: 4, ...(isolated ? { storage: "pending" as const } : {}) }];
    this.select(id, isolated ? "J" : "N");
  }

  select(id: number, action: "A" | "J" | "N" = "A") {
    if (id === this.active || !this.tabs.some(tab => tab.id === id)) return;
    this.send(packet(action, id, this.epoch++));
    this.active = id;
    this.paint(null);
    this.publish();
  }

  close(id: number) {
    const index = this.tabs.findIndex(tab => tab.id === id);
    if (index < 0) return;
    this.send(packet("X", id, this.epoch));
    this.tabs = this.tabs.filter(tab => tab.id !== id);
    if (id === this.active) {
      this.active = 0;
      ++this.epoch;
      this.paint(null);
      if (this.tabs.length) {
        this.select(this.tabs[Math.min(index, this.tabs.length - 1)].id);
        return;
      }
    }
    this.publish();
  }

  visible(on: boolean) {
    if (!this.active || on !== this.hidden) return;
    this.hidden = !on;
    this.send(packet(on ? "V" : "H", this.active, this.epoch));
  }

  input(id: number, action: "G" | "B" | "F" | "S" | "R" | "D" | "U" | "C" | "L" | "K" | "T",
    detail = 0, x = 0, y = 0) {
    if (!id || id !== this.active || this.hidden || this.unconfirmed.has(id)) return;
    if (action === "G" && !pages[detail]) return;
    this.send(packet(action, id, this.epoch, detail, x, y));
  }

  receive(data: unknown) {
    if (data === "ready" && !this.started) {
      this.started = true;
      this.open();
      return;
    }
    if (!this.started) throw new Error("Expected paired session");
    if (typeof data === "string") {
      const isolated = /^isolated ([1-9]\d{0,2})$/.exec(data);
      if (isolated) {
        const id = +isolated[1];
        if (!this.unconfirmed.delete(id)) throw new Error("Unexpected storage acknowledgement");
        this.tabs = this.tabs.map(tab => tab.id === id ? { ...tab, storage: "private" } : tab);
        this.publish();
        return;
      }
      const state = /^state ([1-9]\d{0,2}) ([1-9]\d{0,8}) ([012]) ([0-7])$/.exec(data);
      if (!state || +state[1] > this.highest || +state[2] > this.epoch) throw new Error("Invalid page");
      if (this.unconfirmed.has(+state[1])) throw new Error("Unverified page");
      if (+state[1] === this.active && +state[2] === this.epoch) {
        this.tabs = this.tabs.map(tab => tab.id === this.active ?
          { ...tab, page: +state[3], flags: +state[4] } : tab);
        this.publish();
      }
      return;
    }
    if (!(data instanceof ArrayBuffer) || data.byteLength !== 12 + width * height * 4) {
      throw new Error("Invalid frame size");
    }
    const view = new DataView(data);
    const tab = view.getUint32(0, true);
    const epoch = view.getUint32(4, true);
    const sequence = view.getUint32(8, true);
    if (!tab || tab > this.highest || this.unconfirmed.has(tab) || !epoch || epoch > this.epoch || !sequence || sequence > 65535) {
      throw new Error("Invalid frame owner");
    }
    // A superseded frame still releases its slot. Never draw it in another tab.
    if (tab === this.active && epoch === this.epoch && !this.hidden) {
      this.paint(new Uint8ClampedArray(data, 12));
    }
    this.send(packet("P", tab, epoch, sequence));
  }
}
