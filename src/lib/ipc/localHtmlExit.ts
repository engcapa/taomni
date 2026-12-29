import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { LocalHtmlVersion } from "./localHtml";

export interface HtmlExitClaim {
  operationId: string;
  round: "review" | "check" | "commit";
  documents: LocalHtmlVersion[];
}

/** Only Core can issue a round or select recipients. Event payloads never
 * authorize the renderer to commit a pending discard.
 */
export const localHtmlExitIpc = {
  begin(): Promise<string> {
    return invoke("viewer_local_html", { request: { op: "beginExit" } });
  },
  review(operationId: string): Promise<void> {
    return invoke("viewer_local_html", { request: { op: "reviewExit", operationId } });
  },
  release(operationId: string): Promise<void> {
    return invoke("viewer_local_html", { request: { op: "releaseExit", operationId } });
  },
  claim(instance: string, notice: string): Promise<HtmlExitClaim> {
    return invoke("viewer_local_html", { request: { op: "claimExit", instance, notice } });
  },
  answer(instance: string, notice: string, accepted: boolean): Promise<void> {
    return invoke("viewer_local_html", { request: { op: "answerExit", instance, notice, accepted } });
  },
  async listen(request: (notice: string) => void, abort: (operation: string) => void): Promise<() => void> {
    const win = getCurrentWindow();
    const stopAbort = await win.listen<unknown>("viewer-local-html-exit-abort", event => {
      if (typeof event.payload === "string" && event.payload) abort(event.payload);
    });
    try {
      const stopRequest = await win.listen<unknown>("viewer-local-html-exit", event => {
        if (typeof event.payload === "string" && /^[a-f0-9]{32}$/.test(event.payload)) request(event.payload);
      });
      return () => { stopRequest(); stopAbort(); };
    } catch (error) {
      stopAbort();
      throw error;
    }
  },
};
