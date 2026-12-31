import { openFile } from "./openFile";
import { documentPathKey } from "./openFile/pathIdentity";
import { hasViewerHost } from "./openFile/viewerHosts";
import { sftpStat } from "./sftp";
import { viewerCreateTemp, viewerReleaseTemp } from "./viewer";

type OpenOptions = Parameters<typeof openFile>[1];
interface TemporaryFileRequest {
  /** Stable source identity, never a credential (session/folder/uid or session/path). */
  key: string;
  fileName: string;
  source: "remote-temp" | "mail-attachment";
  readOnlyReason: string;
  download: (path: string) => Promise<void>;
  /** SFTP's transfer queue owns resumable partials until retry/removal/process exit. */
  retainPartialOnFailure?: boolean;
  /** Exact registered destination already owned by a queued resumable retry. */
  retryPath?: string;
}

interface Download {
  readonly copy: Promise<string>;
  readonly mailHtml: boolean;
  opening: number;
  adopted: boolean;
}

const downloads = new Map<string, Download>();
const partialPaths = new Map<string, string>();

function start(key: string, request: TemporaryFileRequest): Download {
  const resumable = request.source === "remote-temp" && request.retainPartialOnFailure;
  const mailHtml = request.source === "mail-attachment" && /\.html?$/i.test(request.fileName);
  const copy = (async () => {
    const retry = request.source === "remote-temp" ? request.retryPath ?? partialPaths.get(key) : undefined;
    const path = retry ?? (await (mailHtml
      ? viewerCreateTemp(request.fileName, [], "mail-attachment")
      : viewerCreateTemp(request.fileName, []))).path;
    if (resumable) partialPaths.set(key, path);
    try {
      await request.download(path);
      partialPaths.delete(key);
      return path;
    } catch (error) {
      if (!resumable) await viewerReleaseTemp(path).catch(() => {});
      throw error;
    }
  })();
  const entry = { copy, mailHtml, opening: 0, adopted: false };
  downloads.set(key, entry);
  void copy.catch(() => {
    if (downloads.get(key) === entry) downloads.delete(key);
  });
  return entry;
}

/** Download ownership is independent of a view; identical sources reuse their copy. */
export async function openTemporaryFile(request: TemporaryFileRequest, options: OpenOptions): Promise<string | void> {
  // Transfer identifiers and retry destinations are local to each provider.
  const key = JSON.stringify([request.source, request.key]);
  for (;;) {
    const existing = downloads.get(key);
    const entry = existing ?? start(key, request);
    entry.opening++;
    let path: string | undefined;
    try {
      path = await entry.copy;
      if (existing && entry.adopted) {
        try {
          // Closing the last host releases the temp. Never reuse a missing copy.
          await sftpStat("", path, "local");
        } catch {
          if (downloads.get(key) === entry) downloads.delete(key);
          continue;
        }
      }
      const result = await openFile({ path, source: request.source, readOnlyReason: request.readOnlyReason }, options);
      entry.adopted = true;
      return result;
    } finally {
      entry.opening--;
      // An unapproved Mail HTML copy has no viewer to clean it up. Wait for
      // overlapping opens and leave adopted copies, system launches and SFTP
      // retries to their existing owners.
      if (path && entry.mailHtml && !entry.opening && !entry.adopted && downloads.get(key) === entry) {
        downloads.delete(key);
        if (!hasViewerHost(documentPathKey(path))) await viewerReleaseTemp(path).catch(() => {});
      }
    }
  }
}
