import type { Offer, Session, Transfer } from "zmodem.js";
import {
  isZfinHeader,
  numberedName,
  stopSessionKeepaliveLocally,
  type ConflictActionType,
  type SendConflictAction,
  type ZmodemCallbacks,
  type ZmodemProgress,
  type ZmodemSendFile,
} from "./zmodemTypes";

const SEND_CHUNK = 64 * 1024;

export interface ZmodemTransferHost {
  readonly callbacks: ZmodemCallbacks;
  isSessionCurrent: (zsession: Session, transferGen: number, connGen: number) => boolean;
  waitForPeer: <T>(operation: Promise<T>) => Promise<T>;
  getSendChain: () => Promise<void>;
  setActive: (active: boolean) => void;
  clearCurrentSession: () => void;
  finishSession: (zsession: Session, transferGen: number, connGen: number) => void;
  resetProtocolState: () => void;
  clearReceiveFinalizeTimer: () => void;
  scheduleReceiveFinalize: (
    zsession: Session,
    transferGen: number,
    connGen: number,
    finalize: () => void,
  ) => void;
}

async function resolveRenamedPath(
  host: ZmodemTransferHost,
  dirBase: string,
  sep: string,
  name: string,
  isStillCurrent: () => boolean,
): Promise<string> {
  const lastDot = name.lastIndexOf(".");
  const stem = lastDot > 0 ? name.slice(0, lastDot) : name;
  const ext = lastDot > 0 ? name.slice(lastDot) : "";

  for (let i = 1; i <= 9999; i++) {
    if (!isStillCurrent()) throw new Error("Transfer interrupted");
    const candidate = dirBase + sep + stem + `(${i})` + ext;
    const taken = await host.waitForPeer(host.callbacks.onCheckFileExists(candidate));
    if (!isStillCurrent()) throw new Error("Transfer interrupted");
    if (!taken) return candidate;
  }
  return dirBase + sep + stem + `(${Date.now()})` + ext;
}

export function runZmodemReceive(
  host: ZmodemTransferHost,
  zsession: Session,
  transferGen: number,
  connGen: number,
): void {
  host.setActive(true);
  host.callbacks.onStateChange("receiving");

  void (async () => {
    let saveDir: string | null;
    try {
      saveDir = await host.waitForPeer(host.callbacks.onSelectSaveDir());
    } catch {
      return;
    }
    if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
    if (!saveDir) {
      try { zsession.abort(); } catch { /* peer may already have closed */ }
      host.resetProtocolState();
      return;
    }

    const sep = saveDir.includes("\\") ? "\\" : "/";
    const dirBase = saveDir.replace(/[/\\]+$/, "");

    let conflictPolicy: ConflictActionType | null = null;
    let pendingOffers = 0;
    let writes = 0;
    let latestOffer = 0;
    let end: "normal" | "timeout" | null = null;
    const finish = () => {
      if (writes || !end || !host.isSessionCurrent(zsession, transferGen, connGen)) return;
      if (end === "timeout") host.resetProtocolState();
      else host.finishSession(zsession, transferGen, connGen);
    };

    zsession.on("offer", (offer: Offer) => {
      if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
      pendingOffers++;
      writes++;
      const offerNumber = ++latestOffer;
      const details = offer.get_details();
      const baseName = details.name;
      const progress: ZmodemProgress = {
        fileName: baseName,
        fileSize: details.size ?? 0,
        bytesTransferred: 0,
      };
      host.callbacks.onStateChange("receiving", progress);

      void (async () => {
        pendingOffers--;
        let handleId: string | null = null;
        let appendChain = Promise.resolve();
        let appendError: unknown = null;

        try {
          const initialPath = dirBase + sep + baseName;
          const exists = await host.waitForPeer(host.callbacks.onCheckFileExists(initialPath));
          if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;

          let resolvedPath = initialPath;
          let shouldSkip = false;

          if (exists) {
            let actionType = conflictPolicy;
            if (actionType === null) {
              const action = await host.waitForPeer(
                host.callbacks.onFileConflict(baseName, pendingOffers > 0),
              );
              if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
              if (action.applyToAll) {
                conflictPolicy = action.type;
              }
              actionType = action.type;
            }

            if (actionType === "skip") {
              shouldSkip = true;
            } else if (actionType === "rename") {
              resolvedPath = await resolveRenamedPath(
                host,
                dirBase,
                sep,
                baseName,
                () => host.isSessionCurrent(zsession, transferGen, connGen),
              );
              if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
            }
          }

          if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
          if (shouldSkip) {
            offer.skip();
            return;
          }

          const openedHandle = await host.callbacks.onOpenWriteStream(resolvedPath);
          handleId = openedHandle;

          if (!host.isSessionCurrent(zsession, transferGen, connGen)) {
            throw new Error("Transfer interrupted");
          }
          const onInput = (octets: number[]) => {
            const chunk = new Uint8Array(octets);
            appendChain = appendChain
              .then(async () => {
                if (!host.isSessionCurrent(zsession, transferGen, connGen) || appendError || handleId == null) {
                  return;
                }
                await host.callbacks.onAppendWriteStream(handleId, chunk);
                if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
                progress.bytesTransferred += chunk.length;
                if (offerNumber === latestOffer) host.callbacks.onProgress({ ...progress });
              })
              .catch((err: unknown) => {
                appendError = err;
              });
          };

          await host.waitForPeer(offer.accept({ on_input: onInput }));
          await appendChain;
          if (!host.isSessionCurrent(zsession, transferGen, connGen)) {
            throw new Error("Transfer interrupted");
          }
          if (appendError) throw appendError;
          if (details.size != null && progress.bytesTransferred !== details.size) {
            throw new Error("Incomplete ZMODEM file");
          }
          await host.callbacks.onCloseWriteStream(handleId);
          handleId = null;
          if (host.isSessionCurrent(zsession, transferGen, connGen)) {
            host.callbacks.onComplete(resolvedPath.replace(/.*[/\\]/, "") || baseName);
          }
        } catch (err: unknown) {
          await appendChain;
          if (handleId) {
            await host.callbacks.onAbortWriteStream(handleId).catch(() => undefined);
          }
          if (host.isSessionCurrent(zsession, transferGen, connGen)) {
            host.callbacks.onError(err instanceof Error ? err.message : String(err));
          }
        }
      })().finally(() => {
        writes--;
        finish();
      });
    });

    zsession.on("session_end", () => {
      if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
      end = "normal";
      host.clearReceiveFinalizeTimer();
      finish();
    });

    zsession.on("receive", (payload: unknown) => {
      if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
      if (isZfinHeader(payload)) {
        host.scheduleReceiveFinalize(zsession, transferGen, connGen, () => {
          end = "timeout";
          finish();
        });
      }
    });

    zsession.start();
  })();
}

export function runZmodemSendAll(
  host: ZmodemTransferHost,
  zsession: Session,
  files: ZmodemSendFile[],
  transferGen: number,
  connGen: number,
): void {
  if (files.length === 0) {
    try { zsession.abort(); } catch { /* ignore */ }
    stopSessionKeepaliveLocally(zsession);
    if (host.isSessionCurrent(zsession, transferGen, connGen)) {
      host.setActive(false);
      host.clearCurrentSession();
      host.callbacks.onStateChange("idle");
    }
    return;
  }

  host.setActive(true);
  const first = files[0];
  const progress: ZmodemProgress = {
    fileName: first.name,
    fileSize: 0,
    bytesTransferred: 0,
  };
  host.callbacks.onStateChange("sending", progress);

  void (async () => {
    let lastFile: string | undefined;
    let sendConflictPolicy: SendConflictAction["type"] | null = null;

    try {
      for (let index = 0; index < files.length; index++) {
        if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
        const { name, path } = files[index];
        const hasMore = index < files.length - 1;
        let handleId: string | null = null;

        try {
          const stream = await host.callbacks.onOpenReadStream(path);
          handleId = stream.handleId;
          if (!host.isSessionCurrent(zsession, transferGen, connGen)) {
            throw new Error("Transfer interrupted");
          }

          progress.fileName = name;
          progress.fileSize = stream.size;
          progress.bytesTransferred = 0;
          host.callbacks.onStateChange("sending", { ...progress });

          let xfer: Transfer | undefined = await host.waitForPeer(zsession.send_offer({
            name,
            size: stream.size,
            mtime: stream.mtime,
          }));
          if (!host.isSessionCurrent(zsession, transferGen, connGen)) {
            throw new Error("Transfer interrupted");
          }

          if (!xfer) {
            const onSendConflict = host.callbacks.onSendConflict;
            if (!onSendConflict) {
              host.callbacks.onError(`Remote skipped file: ${name}`);
              await host.callbacks.onCloseReadStream(handleId);
              handleId = null;
              continue;
            }

            let actionType = sendConflictPolicy;
            if (actionType === null) {
              const action = await host.waitForPeer(onSendConflict(name, hasMore));
              if (!host.isSessionCurrent(zsession, transferGen, connGen)) {
                throw new Error("Transfer interrupted");
              }
              if (action.applyToAll) sendConflictPolicy = action.type;
              actionType = action.type;
            }

            if (actionType === "skip") {
              await host.callbacks.onCloseReadStream(handleId);
              handleId = null;
              continue;
            }

            let accepted = false;
            for (let n = 1; n <= 9999; n++) {
              if (!host.isSessionCurrent(zsession, transferGen, connGen)) {
                throw new Error("Transfer interrupted");
              }
              const newName = numberedName(name, n);
              xfer = await host.waitForPeer(zsession.send_offer({
                name: newName,
                size: stream.size,
                mtime: stream.mtime,
              }));
              if (!host.isSessionCurrent(zsession, transferGen, connGen)) {
                throw new Error("Transfer interrupted");
              }
              if (xfer) {
                progress.fileName = newName;
                host.callbacks.onStateChange("sending", { ...progress });
                accepted = true;
                break;
              }
            }

            if (!accepted) {
              if (host.isSessionCurrent(zsession, transferGen, connGen)) {
                host.callbacks.onError(`Could not send ${name}: remote rejected all rename attempts`);
              }
              await host.callbacks.onCloseReadStream(handleId);
              handleId = null;
              continue;
            }
          }

          for (;;) {
            if (!host.isSessionCurrent(zsession, transferGen, connGen)) {
              throw new Error("Transfer interrupted");
            }
            const chunk = await host.callbacks.onReadStream(handleId, SEND_CHUNK);
            if (!host.isSessionCurrent(zsession, transferGen, connGen)) {
              throw new Error("Transfer interrupted");
            }
            if (chunk.length === 0) break;
            xfer!.send(chunk);
            await host.waitForPeer(host.getSendChain());
            if (!host.isSessionCurrent(zsession, transferGen, connGen)) {
              throw new Error("Transfer interrupted");
            }
            progress.bytesTransferred += chunk.length;
            host.callbacks.onProgress({ ...progress });
          }

          await host.callbacks.onCloseReadStream(handleId);
          handleId = null;
          if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
          if (progress.bytesTransferred !== stream.size) throw new Error("Incomplete ZMODEM file");
          await host.waitForPeer(xfer!.end(new Uint8Array()));
          await host.waitForPeer(host.getSendChain());
          if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
          if (index !== files.length - 1) host.callbacks.onComplete(progress.fileName);
          else lastFile = progress.fileName;
        } catch (err) {
          if (handleId) {
            await host.callbacks.onCloseReadStream(handleId).catch(() => undefined);
          }
          throw err;
        }
      }

      if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
      await host.waitForPeer(zsession.close());
      await host.waitForPeer(host.getSendChain());
      if (lastFile && host.isSessionCurrent(zsession, transferGen, connGen)) {
        host.callbacks.onComplete(lastFile);
      }
    } catch (err) {
      if (!host.isSessionCurrent(zsession, transferGen, connGen)) return;
      try {
        zsession.abort();
      } catch {
        /* session may already be closed */
      }
      stopSessionKeepaliveLocally(zsession);
      host.callbacks.onError(err instanceof Error ? err.message : String(err));
    } finally {
      host.finishSession(zsession, transferGen, connGen);
    }
  })();
}
