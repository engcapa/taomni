import { t } from "../i18n";

interface BrowserBookmark {
  id: string;
  host: string;
  port: number;
}

type Source = "legacy-browser-session" | "workspace";
type Receipt = { ok: true; deduplicated?: boolean } | { ok: false; error: string; deduplicated?: boolean };

interface BookmarkActions {
  source: Source;
  openWebLink: (request: { href: string; source: Source }) => Promise<Receipt>;
  markConnected: (id: string) => Promise<void>;
  setStatusMessage: (message: string) => void;
}

// Keep the legacy saved-session spelling. Validation belongs to the link service.
export function browserUrlFromSession(session: Pick<BrowserBookmark, "host" | "port">): string | null {
  const target = session.host.trim();
  if (!target) return null;
  if (/^https?:\/\//i.test(target)) return target;
  const withoutSlashes = target.replace(/^\/+/, "");
  const port = session.port > 0 ? `:${session.port}` : "";
  return `https://${withoutSlashes}${port}`;
}

/** A bookmark becomes recent only after its own explicit dispatch succeeds.
 * The session store ignores transient Quick Connect IDs and deleted records.
 */
export async function openBrowserBookmark(
  session: BrowserBookmark,
  { source, openWebLink, markConnected, setStatusMessage }: BookmarkActions,
): Promise<void> {
  const { id } = session;
  const href = browserUrlFromSession(session);
  if (!href) {
    setStatusMessage(t("status.browserSessionMissing"));
    return;
  }

  let result: Receipt;
  try {
    result = await openWebLink({ href, source });
  } catch {
    setStatusMessage(t("links.openFailed"));
    return;
  }
  if (result.deduplicated) return;
  if (!result.ok) {
    setStatusMessage(result.error);
    return;
  }
  try {
    await markConnected(id);
  } catch {
    // Retrying the handoff here would open the destination a second time.
    setStatusMessage(t("links.recentUpdateFailed"));
  }
}
