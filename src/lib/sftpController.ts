import { useCallback } from "react";
import {
  joinPath,
  listenSftpComplete,
  listenSftpPaused,
  listenSftpProgress,
  sftpCancelTransfer,
  sftpChmod,
  sftpDownload,
  sftpDownloadDir,
  sftpListLocal,
  sftpListRemote,
  sftpLocalHome,
  sftpMkdir,
  sftpPauseTransfer,
  sftpRemove,
  sftpRename,
  sftpResumeTransfer,
  sftpStat,
  sftpUpload,
  sftpUploadBytes,
  sftpUploadDir,
  sftpWriteFileText,
  type FileEntry,
  type FsSide,
  type TransferCompletePayload,
} from "./sftp";
import { newTransferId, useTransferStore } from "../stores/transferStore";
import { useSftpStore, type PaneSide } from "../stores/sftpStore";
import { useAppStore } from "../stores/appStore";
import { encodeBase64 } from "./ipc";
import { openTemporaryFile } from "./fileOpenTemp";
import { getLocale } from "./i18n";

export interface TransferStartOpts {
  openAfter?: boolean;
}

export function useSftpController(sessionId: string) {
  const refreshPane = useSftpStore((s) => s.refreshPane);
  const setStatus = useAppStore((s) => s.setStatusMessage);
  const addTransfer = useTransferStore((s) => s.add);
  const patchTransfer = useTransferStore((s) => s.patch);
  const setTransferState = useTransferStore((s) => s.setState);

  const runTransfer = useCallback(
    async (transferId: string, refreshSide: PaneSide, start: () => Promise<void>) => {
      const listeners: Array<() => void> = [];
      let finished = false;
      const complete = (payload: TransferCompletePayload) => {
        if (finished) return;
        finished = true;
        for (const unlisten of listeners) unlisten();
        if (payload.success) {
          setTransferState(transferId, "done");
          setStatus(`Transfer complete: ${transferId}`);
          void refreshPane(sessionId, refreshSide);
        } else {
          const error = payload.error ?? "transfer failed";
          const cancelled = /^(?:transfer )?cancel(?:led|ed)\b/i.test(error);
          setTransferState(transferId, cancelled ? "cancelled" : "error", error);
        }
      };

      try {
        // Listen before dispatch, including for synchronous browser completions.
        listeners.push(await listenSftpProgress(transferId, (payload) => {
          if (finished) return;
          patchTransfer(transferId, {
            bytes: payload.bytes,
            size: payload.total,
            rate: payload.rate,
            eta: payload.eta,
            state: "running",
            ...(payload.phase ? { phase: payload.phase } : {}),
            ...(payload.resumeBytes !== undefined ? { resumeBytes: payload.resumeBytes } : {}),
            ...(payload.restarted !== undefined ? { restarted: payload.restarted } : {}),
          });
        }));
        listeners.push(await listenSftpPaused(transferId, (payload) => {
          if (!finished) patchTransfer(transferId, { bytes: payload.bytes, rate: 0, eta: 0, state: "paused" });
        }));
        listeners.push(await listenSftpComplete(transferId, complete));
        await start();
      } catch (err) {
        // Session lookup can reject before a native worker emits completion.
        complete({ success: false, error: err instanceof Error ? err.message : String(err) });
        throw err;
      }
    },
    [patchTransfer, refreshPane, sessionId, setStatus, setTransferState],
  );

  const upload = useCallback(
    async (
      entry: FileEntry,
      remoteDir: string,
      opts: TransferStartOpts = {},
    ) => {
      const isDir = entry.fileType === "dir";
      const transferId = newTransferId();
      const remotePath = joinPath(remoteDir, entry.name);
      addTransfer({
        id: transferId,
        sessionId,
        direction: "upload",
        kind: isDir ? "dir" : "file",
        localPath: entry.path,
        remotePath,
        // For folders the backend pre-walks to compute the byte total and
        // emits an initial 0/total progress frame; seed `size: 0` so the UI
        // doesn't briefly show a misleading "directory size" reading.
        size: isDir ? 0 : entry.size,
        bytes: 0,
        rate: 0,
        eta: 0,
        state: "queued",
        startedAt: Date.now(),
        openAfter: isDir ? false : opts.openAfter,
      });
      // Await listener registration so any synchronous completion event from
      // the stub layer cannot race past the listeners.
      try {
        await runTransfer(transferId, "remote", async () => {
          if (isDir) {
            await sftpUploadDir(sessionId, transferId, entry.path, remotePath);
          } else {
            await sftpUpload(sessionId, transferId, entry.path, remotePath, !!opts.openAfter);
          }
        });
      } catch (err) {
        setStatus(`Upload failed: ${err instanceof Error ? err.message : err}`);
      }
    },
    [addTransfer, sessionId, setStatus, runTransfer],
  );

  const uploadBlob = useCallback(
    async (
      remoteDir: string,
      file: File,
    ) => {
      const transferId = newTransferId();
      const remotePath = joinPath(remoteDir, file.name);
      addTransfer({
        id: transferId,
        sessionId,
        direction: "upload",
        kind: "file",
        localPath: `OS:${file.name}`,
        remotePath,
        size: file.size,
        bytes: 0,
        rate: 0,
        eta: 0,
        state: "queued",
        startedAt: Date.now(),
      });
      try {
        await runTransfer(transferId, "remote", async () => {
          const arrayBuffer = await file.arrayBuffer();
          const bytes = new Uint8Array(arrayBuffer);
          let binary = "";
          const CHUNK = 0x8000;
          for (let i = 0; i < bytes.length; i += CHUNK) {
            binary += String.fromCharCode.apply(
              null,
              Array.from(bytes.subarray(i, Math.min(i + CHUNK, bytes.length))),
            );
          }
          const b64 = btoa(binary);
          await sftpUploadBytes(sessionId, transferId, file.name, remotePath, b64);
        });
      } catch (err) {
        setStatus(`Upload failed: ${err instanceof Error ? err.message : err}`);
      }
    },
    [addTransfer, sessionId, setStatus, runTransfer],
  );

  const download = useCallback(
    async (
      entry: FileEntry,
      localDir: string,
      opts: TransferStartOpts = {},
    ) => {
      const isDir = entry.fileType === "dir";
      if (opts.openAfter && !isDir) {
        try {
          await openTemporaryFile({
            key: JSON.stringify(["sftp", sessionId, entry.path]),
            fileName: entry.name,
            source: "remote-temp",
            readOnlyReason: getLocale().startsWith("zh") ? "远程文件 · 只读副本" : "Remote file · read-only copy",
            retainPartialOnFailure: true,
            download: async (localPath) => {
              const previous = useTransferStore.getState().items.find((item) => item.localPath === localPath && item.remotePath === entry.path && item.sessionId === sessionId && ["error", "cancelled"].includes(item.state));
              if (previous) useTransferStore.getState().remove(previous.id);
              const transferId = newTransferId();
              addTransfer({
                id: transferId, sessionId, direction: "download", kind: "file",
                localPath, remotePath: entry.path, size: entry.size, bytes: 0,
                rate: 0, eta: 0, state: "queued", startedAt: Date.now(), openAfter: true,
              });
              // Backend open_after launches the OS app; all opening now belongs
              // to the shared service after the download has finished.
              await runTransfer(transferId, "local", () => sftpDownload(sessionId, transferId, entry.path, localPath, false));
            },
          }, { context: "sftp-remote" });
        } catch (err) {
          setStatus(`Download failed: ${err instanceof Error ? err.message : err}`);
        }
        return;
      }
      // Defensive fallback: in some bootstrap orderings (notably the
      // detached SFTP window which races attach + first download) the
      // local pane's path can still be empty when the user clicks
      // "Download to local". Without a usable directory the backend
      // receives a bare filename, writes nowhere visible, and the
      // transfer row sits at "queued" forever — looking like a hang.
      // Try to resolve the local home as a last-ditch destination;
      // if even that fails, surface a real error instead of stalling.
      let dir = localDir;
      if (!dir) {
        try {
          dir = await sftpLocalHome();
        } catch {
          dir = "";
        }
      }
      if (!dir) {
        setStatus(
          "Download failed: local destination folder is unknown. Open the SFTP browser, pick a folder in the LOCAL pane, and try again.",
        );
        return;
      }
      const transferId = newTransferId();
      const localPath = joinPath(dir, entry.name);
      addTransfer({
        id: transferId,
        sessionId,
        direction: "download",
        kind: isDir ? "dir" : "file",
        localPath,
        remotePath: entry.path,
        // Same reasoning as the upload path: the backend pre-walks the remote
        // tree to derive an accurate total before any bytes are emitted.
        size: isDir ? 0 : entry.size,
        bytes: 0,
        rate: 0,
        eta: 0,
        state: "queued",
        startedAt: Date.now(),
        openAfter: isDir ? false : opts.openAfter,
      });
      try {
        await runTransfer(transferId, "local", async () => {
          if (isDir) {
            await sftpDownloadDir(sessionId, transferId, entry.path, localPath);
          } else {
            await sftpDownload(sessionId, transferId, entry.path, localPath, false);
          }
        });
      } catch (err) {
        setStatus(`Download failed: ${err instanceof Error ? err.message : err}`);
      }
    },
    [addTransfer, sessionId, setStatus, runTransfer],
  );

  const mkdir = useCallback(
    async (parent: string, name: string, side: FsSide) => {
      const target = joinPath(parent, name);
      try {
        await sftpMkdir(sessionId, target, side);
        await refreshPane(sessionId, side);
      } catch (err) {
        setStatus(`mkdir failed: ${err instanceof Error ? err.message : err}`);
      }
    },
    [refreshPane, sessionId, setStatus],
  );

  const remove = useCallback(
    async (path: string, side: FsSide, recursive = true) => {
      try {
        await sftpRemove(sessionId, path, side, recursive);
        await refreshPane(sessionId, side);
      } catch (err) {
        setStatus(`Delete failed: ${err instanceof Error ? err.message : err}`);
      }
    },
    [refreshPane, sessionId, setStatus],
  );

  const rename = useCallback(
    async (oldPath: string, newName: string, side: FsSide) => {
      const parent = oldPath.includes("/")
        ? oldPath.slice(0, oldPath.lastIndexOf("/")) || "/"
        : "";
      const newPath = joinPath(parent, newName);
      try {
        await sftpRename(sessionId, oldPath, newPath, side);
        await refreshPane(sessionId, side);
      } catch (err) {
        setStatus(`Rename failed: ${err instanceof Error ? err.message : err}`);
      }
    },
    [refreshPane, sessionId, setStatus],
  );

  const cancelTransfer = useCallback(async (transferId: string) => {
    try {
      await sftpCancelTransfer(transferId);
      // The IPC acknowledges the cancellation request, not worker shutdown.
      // Let its completion event enable Retry after file handles are released.
    } catch (err) {
      setStatus(`Cancel failed: ${err instanceof Error ? err.message : err}`);
    }
  }, [setStatus]);

  const pauseTransfer = useCallback(async (transferId: string) => {
    try {
      await sftpPauseTransfer(transferId);
      // Reflect the pause optimistically so the UI updates even if the backend
      // chunk loop hasn't observed the flag yet.
      if (useTransferStore.getState().byId(transferId)?.state === "running") {
        patchTransfer(transferId, { state: "paused", rate: 0, eta: 0 });
      }
    } catch (err) {
      setStatus(`Pause failed: ${err instanceof Error ? err.message : err}`);
    }
  }, [patchTransfer, setStatus]);

  const resumeTransfer = useCallback(async (transferId: string) => {
    try {
      await sftpResumeTransfer(transferId);
      if (useTransferStore.getState().byId(transferId)?.state === "paused") {
        patchTransfer(transferId, { state: "running" });
      }
    } catch (err) {
      setStatus(`Resume failed: ${err instanceof Error ? err.message : err}`);
    }
  }, [patchTransfer, setStatus]);

  const retryTransfer = useCallback(async (previousId: string) => {
    const item = useTransferStore.getState().byId(previousId);
    if (!item || !["cancelled", "error"].includes(item.state)) return;
    const transferId = newTransferId();
    const { direction, remotePath, localPath, kind, openAfter } = item;
    // Use the explicit `kind` recorded at enqueue time. The previous
    // `size === 0` heuristic mis-classified legitimate empty files as
    // directories and routed them through the dir command.
    const isDir = kind === "dir";
    // Replace the existing row but give the backend attempt a fresh identity.
    // Cancellation completes asynchronously; late events and cleanup from the
    // old worker must never cancel the retry or remove its native handle.
    patchTransfer(previousId, {
      id: transferId,
      state: "queued",
      bytes: 0,
      rate: 0,
      eta: 0,
      error: null,
      startedAt: Date.now(),
      finishedAt: null,
      phase: undefined,
      resumeBytes: undefined,
      restarted: undefined,
    });
    try {
      await runTransfer(transferId, direction === "upload" ? "remote" : "local", async () => {
        if (direction === "upload") {
          if (isDir) {
            await sftpUploadDir(sessionId, transferId, localPath, remotePath);
          } else {
            await sftpUpload(sessionId, transferId, localPath, remotePath, !!openAfter);
          }
        } else {
          if (isDir) {
            await sftpDownloadDir(sessionId, transferId, remotePath, localPath);
          } else {
            if (openAfter) {
              await openTemporaryFile({
                key: JSON.stringify(["sftp", sessionId, remotePath]),
                fileName: remotePath.split("/").pop() || "download",
                source: "remote-temp", retryPath: localPath, retainPartialOnFailure: true,
                readOnlyReason: getLocale().startsWith("zh") ? "远程文件 · 只读副本" : "Remote file · read-only copy",
                download: () => sftpDownload(sessionId, transferId, remotePath, localPath, false),
              }, { context: "sftp-remote" });
            } else {
              await sftpDownload(sessionId, transferId, remotePath, localPath, false);
            }
          }
        }
      });
    } catch (err) {
      setStatus(`Retry failed: ${err instanceof Error ? err.message : err}`);
    }
  }, [patchTransfer, sessionId, setStatus, runTransfer]);

  const chmod = useCallback(
    async (path: string, mode: number, side: FsSide) => {
      try {
        await sftpChmod(sessionId, path, mode, side);
        await refreshPane(sessionId, side);
        if (side === "remote") {
          const actualMode = (await sftpStat(sessionId, path, side)).mode & 0o777;
          const requestedMode = mode & 0o777;
          if (actualMode !== requestedMode) {
            throw new Error(
              `remote server ignored requested permissions (expected ${requestedMode.toString(8)}, got ${actualMode.toString(8)})`,
            );
          }
        }
        setStatus(`Permissions updated: ${path}`);
      } catch (err) {
        setStatus(`chmod failed: ${err instanceof Error ? err.message : err}`);
      }
    },
    [refreshPane, sessionId, setStatus],
  );

  const chmodRecursive = useCallback(
    async (path: string, mode: number, side: FsSide) => {
      const listFn = side === "remote"
        ? (p: string) => sftpListRemote(sessionId, p)
        : (p: string) => sftpListLocal(p);
      const visit = async (p: string, isDir: boolean): Promise<void> => {
        try {
          await sftpChmod(sessionId, p, mode, side);
        } catch (err) {
          setStatus(`chmod ${p} failed: ${err instanceof Error ? err.message : err}`);
        }
        if (!isDir) return;
        let children: FileEntry[] = [];
        try {
          children = await listFn(p);
        } catch (err) {
          setStatus(`Listing ${p} failed: ${err instanceof Error ? err.message : err}`);
          return;
        }
        for (const c of children) {
          if (c.fileType === "symlink") {
            // Don't follow symlinks; chmod the link itself is a no-op on most
            // SFTP servers, so just skip to avoid surprises.
            continue;
          }
          await visit(c.path, c.fileType === "dir");
        }
      };
      try {
        await visit(path, true);
        await refreshPane(sessionId, side);
      } catch (err) {
        setStatus(`Recursive chmod failed: ${err instanceof Error ? err.message : err}`);
      }
    },
    [refreshPane, sessionId, setStatus],
  );

  const createFile = useCallback(
    async (parent: string, name: string, side: FsSide) => {
      const target = joinPath(parent, name);
      try {
        await sftpWriteFileText(sessionId, target, side, "");
        await refreshPane(sessionId, side);
      } catch (err) {
        setStatus(`Create file failed: ${err instanceof Error ? err.message : err}`);
      }
    },
    [refreshPane, sessionId, setStatus],
  );

  const encodedAuth = useCallback((value: string | null): string | null => {
    if (value == null) return null;
    return encodeBase64(value);
  }, []);

  return {
    upload,
    uploadBlob,
    download,
    mkdir,
    remove,
    rename,
    chmod,
    chmodRecursive,
    createFile,
    cancelTransfer,
    pauseTransfer,
    resumeTransfer,
    retryTransfer,
    encodedAuth,
  };
}
