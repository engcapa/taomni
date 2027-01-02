export type Device = "microphone" | "camera" | "screen";
export type Decision = "deny" | "block" | "allowOnce" | "allowSession" | "shareDesktop" | "revoke";
export type Track = {
  request: number; document: number; origin: string; top: string; device: Device;
  phase: "ask" | "sending" | "starting" | "sharedVideo" | "active" | "stopping";
};
export type MediaState = { tracks: Track[]; issue?: "blocked" | "unavailable" | "save" | "privacy" | "portal" };
export type Reply = (track: Track, action: Decision) => void;

export class DeviceAccess {
  private last = 0;
  private current = 0;
  private enabled = false;
  private readonly tracks = new Map<number, Track>();

  constructor(private readonly send: (body: object) => void, private readonly publish: (state: MediaState) => void) {}

  capabilities(flags: number, document: number) {
    this.enabled = !!(flags & 4);
    this.current = document;
  }

  private update(issue?: MediaState["issue"]) {
    this.publish({ tracks: [...this.tracks.values()], issue });
  }

  request(id: number, document: number, code: number, text: string, visible: boolean) {
    const [origin, top, ...extra] = text.split("\n");
    const bit = code & 255;
    const policy = code - bit;
    if (!this.enabled || !document || this.current !== document || id !== this.last + 1 ||
      ![1, 2, 8].includes(bit) || ![0, 256, 512].includes(policy) || (policy === 512 && bit === 8) ||
      this.tracks.size >= 4 || extra.length || ![origin, top].every((value) =>
        value?.startsWith("https://") && value.length <= 512 && new URL(value).origin === value)) throw Error("media-request");
    this.last = id;
    const track: Track = { request: id, document, origin, top, phase: "ask",
      device: bit === 1 ? "microphone" : bit === 2 ? "camera" : "screen" };
    this.tracks.set(id, track);
    if (policy === 256 || !visible) this.choose(track, "deny", visible);
    else if (policy === 512) this.choose(track, "allowSession", visible);
    else this.update();
  }

  choose(track: Track, action: Decision, visible: boolean) {
    if (this.tracks.get(track.request) !== track) return;
    if (action === "revoke") {
      if (track.phase !== "active" && track.phase !== "sharedVideo" && track.phase !== "starting") return;
    } else {
      if (track.phase !== "ask" || track.document !== this.current || (!visible && action !== "deny")) return;
      if (action !== "deny" && action !== "block" && (track.device === "screen") !== (action === "shareDesktop")) return;
    }
    this.tracks.set(track.request, { ...track, phase: action === "revoke" ? "stopping" : "sending" });
    this.update();
    this.send({ kind: "mediaDecision", request: track.request, document: track.document, action });
  }

  outcome(id: number, document: number, code: number) {
    const track = this.tracks.get(id);
    if (!this.enabled || !track || track.document !== document ||
      !Number.isInteger(code) || code < 0 || (code > 9 && code !== 11) ||
      (code === 11 && (track.device === "microphone" || !["starting", "active", "stopping"].includes(track.phase))) || (code === 9 && track.device !== "screen") ||
      (code >= 8 && track.phase === "ask")) throw Error("media-outcome");
    if (code === 1 || code === 2 || code === 6 || code === 11) {
      if (track.phase === "ask") throw Error("media-unapproved");
      this.tracks.set(id, { ...track, phase: code === 6 || track.phase === "stopping"
        ? "stopping" : code === 11 ? "sharedVideo" : code === 2 ? "active" : "starting" });
    } else this.tracks.delete(id);
    this.update(code === 0 ? "blocked" : code === 5 ? "unavailable" : code === 7 ? "save"
      : code === 8 ? "privacy" : code === 9 ? "portal" : undefined);
  }
}
