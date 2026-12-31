/** Identity of a Browser session at the time its link was offered.
 * Do not carry credentials, options or other session fields into the receipt.
 */
export interface BookmarkTarget {
  readonly created_at: number;
  readonly host: string;
  readonly port: number;
}

export type MarkConnected = (id: string, bookmark?: BookmarkTarget) => Promise<void>;

export function sameBookmark(session: BookmarkTarget, expected: BookmarkTarget): boolean {
  return session.created_at === expected.created_at
    && session.host === expected.host && session.port === expected.port;
}

export function acceptsConnection(
  session: BookmarkTarget & { session_type: string },
  expected?: BookmarkTarget,
): boolean {
  return expected
    ? session.session_type === "Browser" && sameBookmark(session, expected)
    : session.session_type !== "Browser";
}
