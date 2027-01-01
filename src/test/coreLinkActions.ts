import { vi } from "vitest";
import * as client from "../lib/webLinks/client";
import * as dialogs from "../lib/appDialogs";
import * as sftp from "../lib/sftp";

/** Exercise the real link menu, dispatcher, intent IDs and cancellation.
 * Only the native offer, app review and terminal receipt are controlled. */
export function observeCoreLinkActions() {
  const tickets = new Map<string, client.LinkProposal>();
  const read = vi.spyOn(client, "readWebLinkPreference").mockResolvedValue({
    target: "ask", revision: "choice:1", warning: false,
  });
  vi.spyOn(client, "listenWebLinkPreference").mockResolvedValue(() => undefined);
  const prepare = vi.spyOn(client, "prepareWebLink").mockImplementation(async request => {
    const token = crypto.randomUUID().replaceAll("-", "");
    tickets.set(token, request);
    return {
      token, href: request.href, warning: false,
      target: request.target === "default" ? "ask" : request.target,
    };
  });
  const system = vi.fn<(request: client.LinkProposal) => void>();
  const decide = vi.spyOn(client, "decideWebLink").mockImplementation(async (token, action) => {
    const request = tickets.get(token);
    if (!request || !tickets.delete(token)) throw new Error("Unexpected link decision");
    if (action === "system") system(request);
    return { main: true };
  });
  const review = vi.spyOn(dialogs, "webLinkAppDialog").mockResolvedValue("cancel");
  const direct = vi.spyOn(sftp, "openExternalUrl").mockRejectedValue(new Error("Unmediated system open"));
  return { read, prepare, review, decide, system, direct };
}
