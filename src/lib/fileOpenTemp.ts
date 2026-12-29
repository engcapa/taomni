import { openFile } from "./openFile";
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

const downloads = new Map<string, Promise<string>>();
const partialPaths = new Map<string, string>();

/** Download ownership is independent of a view; identical sources reuse their copy. */
export async function openTemporaryFile(request: TemporaryFileRequest, options: OpenOptions): Promise<string | void> {
  // Transfer identifiers are local to a provider. A Mail selection must never
  // borrow a completed download or a retry destination from another provider.
  const key = JSON.stringify([request.source, request.key]);
  const resumable = request.source === "remote-temp" && request.retainPartialOnFailure;
  let download = downloads.get(key);
  if (download) {
    const path = await download;
    try {
      // Closing the last host releases the temp. Never reuse a missing copy.
      await sftpStat("", path, "local");
    } catch {
      if (downloads.get(key) === download) downloads.delete(key);
      download = downloads.get(key);
    }
  }
  if (!download) {
    const task = (async () => {
      const retry = request.source === "remote-temp" ? request.retryPath ?? partialPaths.get(key) : undefined;
      const mailHtml = request.source === "mail-attachment" && /\.html?$/i.test(request.fileName);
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
    downloads.set(key, task);
    download = task;
    void task.catch(() => {
      if (downloads.get(key) === task) downloads.delete(key);
    });
  }
  const path = await download;
  // A successfully downloaded copy remains registered even if routing fails;
  // retry can reuse it. The backend owns final release and process-exit cleanup.
  return openFile({ path, source: request.source, readOnlyReason: request.readOnlyReason }, options);
}
