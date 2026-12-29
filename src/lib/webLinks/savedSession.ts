import { t } from "../i18n";

interface BrowserBookmark {
  id: string;
  host: string;
  port: number;
  created_at: number;
}

type Source = "legacy-browser-session" | "workspace";
type Receipt = { ok: true; handled?: string; deduplicated?: boolean } | { ok: false; error: string; deduplicated?: boolean };

interface BookmarkActions {
  source: Source;
  openWebLink: (request: { href: string; source: Source; isValid?: () => boolean }) => Promise<Receipt>;
  lookup: (id: string) => BrowserBookmark | undefined;
  transient?: boolean;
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
  { source, openWebLink, markConnected, setStatusMessage, lookup, transient }: BookmarkActions,
): Promise<void> {
  const { id, created_at } = session;
  const href = browserUrlFromSession(session);
  if (!href) {
    setStatusMessage(t("status.browserSessionMissing"));
    return;
  }

  let result: Receipt;
  // Only the Quick Connect entry point can declare a transient record.
  // A deleted, edited or replaced bookmark is never a Quick Connect.
  const current = transient ? undefined : () => {
    const live = lookup(id);
    return !!live && live.created_at === created_at && browserUrlFromSession(live) === href;
  };
  if (current && !current()) return;
  try {
    result = await openWebLink({ href, source, ...(current ? { isValid: current } : {}) });
  } catch {
    setStatusMessage(t("links.openFailed"));
    return;
  }
  if (result.deduplicated || (result.ok && result.handled) || (current && !current())) return;
  if (!result.ok) {
    setStatusMessage(result.error);
    return;
  }
  if (transient) return;
  try {
    await markConnected(id);
  } catch {
    // Retrying the handoff here would open the destination a second time.
    setStatusMessage(t("links.recentUpdateFailed"));
  }
}
