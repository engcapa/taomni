// Transient state for a single, authenticated page stream. IDs originate in
// CEF. A decision never contains a destination URL, a path or a proxy key.
export type WebDialog = {
  request: number;
  document: number;
  code: 1 | 2 | 3 | 4 | 5 | 6;
  origin: string;
  message: string;
  initial: string;
};
export type DialogResult = { accept: boolean; text?: string; username?: string; password?: string };
export type DialogReply = (dialog: WebDialog, reply: DialogResult) => void;

export class WebDialogs {
  private last = 0;
  private pending?: WebDialog;
  private answered = false;

  constructor(private readonly send: (message: object) => void,
    private readonly show: (dialog?: WebDialog) => void) {}

  event(request: number, doc: number, code: number, raw: string, interactive: boolean) {
    if (!code) {
      if (!this.pending || this.pending.request !== request || this.pending.document !== doc || raw) {
        throw Error("dialog-receipt");
      }
      this.pending = undefined;
      this.show();
      return;
    }
    if (this.pending || request !== this.last + 1 || code > 6 || (!doc && code !== 6)) {
      throw Error("dialog-order");
    }
    const data = JSON.parse(raw);
    if (!data || typeof data !== "object" || Object.keys(data).length !== 3 ||
        typeof data.origin !== "string" || data.origin.length > 512 ||
        typeof data.message !== "string" || data.message.length > 4096 ||
        typeof data.initial !== "string" || data.initial.length > 2048 ||
        (code !== 3 && data.initial) || ((code === 4 || code === 5) && data.message)) {
      throw Error("dialog-data");
    }
    const url = new URL(data.origin);
    if (url.origin !== data.origin || !["http:", "https:"].includes(url.protocol)) {
      throw Error("dialog-origin");
    }
    this.last = request;
    this.answered = false;
    this.pending = Object.freeze({ ...data, code, document: doc, request });
    if (interactive) this.show(this.pending);
    else this.cancel();
  }

  cancel() {
    if (this.pending) this.reply(this.pending, { accept: false }, false);
  }

  reply(dialog: WebDialog, result: DialogResult, interactive: boolean) {
    if (!this.pending || dialog !== this.pending || this.answered) return;
    const accept = result.accept && interactive;
    const { request, document, code } = dialog;
    const text = accept && code === 3 ? result.text ?? "" : "";
    const username = accept && code === 6 ? result.username ?? "" : "";
    const password = accept && code === 6 ? result.password ?? "" : "";
    if ([text, username, password].some((s) => s.length > 2048 || s.includes("\0"))) return;
    this.answered = true;
    this.send({ kind: "dialogDecision", request, document, accept, text, username, password });
  }
}
