import { Sentry, type Detection, type Session } from "zmodem.js";
import { runZmodemReceive, runZmodemSendAll, type ZmodemTransferHost } from "./zmodemTransfer";
import {
  stopSessionKeepaliveLocally,
  type ZmodemCallbacks,
  type ZmodemSendFile,
  type ZmodemSender,
} from "./zmodemTypes";

export type {
  ConflictAction,
  ConflictActionType,
  SendConflictAction,
  ZmodemCallbacks,
  ZmodemProgress,
  ZmodemReadStream,
  ZmodemSendFile,
  ZmodemState,
} from "./zmodemTypes";

const RECEIVE_FINALIZE_GRACE_MS = 750;

/**
 * Wraps a zmodem.js Sentry to detect and handle ZMODEM transfers over the
 * existing SSH byte stream. Feed all terminal output through consume();
 * the sentry routes non-ZMODEM bytes to onTerminalData and takes over the
 * channel when a handshake is detected.
 */
export class ZmodemSession {
  private sentry: Sentry;
  private readonly interrupted = new Set<() => void>();
  private connectionGeneration = 0;
  private sentryGeneration = 0;
  private transferGeneration = 0;
  private active = false;
  private abortingActiveTransfer = false;
  private pendingSend: ZmodemSendFile[] = [];
  private sendChain: Promise<void> = Promise.resolve();
  private sendErrorReported = false;
  private currentSession: Session | null = null;
  private receiveFinalizeTimer: ReturnType<typeof setTimeout> | null = null;
  private pendingSendDetection: Detection | null = null;
  private selectingSendFiles = false;
  private sendSelectionId = 0;
  private readonly transferHost: ZmodemTransferHost;

  constructor(
    private readonly sender: ZmodemSender,
    private readonly callbacks: ZmodemCallbacks,
  ) {
    this.transferHost = {
      callbacks: this.callbacks,
      isSessionCurrent: (zsession, transferGen, connGen) =>
        this.isSessionCurrent(zsession, transferGen, connGen),
      waitForPeer: (operation) => this.waitForPeer(operation),
      getSendChain: () => this.sendChain,
      setActive: (active) => {
        this.active = active;
      },
      clearCurrentSession: () => {
        this.currentSession = null;
      },
      finishSession: (zsession, transferGen, connGen) =>
        this.finishSession(zsession, transferGen, connGen),
      resetProtocolState: () => this.resetProtocolState(),
      clearReceiveFinalizeTimer: () => this.clearReceiveFinalizeTimer(),
      scheduleReceiveFinalize: (zsession, transferGen, connGen, finalize) =>
        this.scheduleReceiveFinalize(zsession, transferGen, connGen, finalize),
    };
    this.sentry = this.createSentry();
  }

  /**
   * Advance connection ownership (e.g., on SSH reconnect) so any in-flight
   * callbacks or keepalives from a previous connection can never write to or
   * error on the newly attached transport.
   */
  rebindConnection(): number {
    this.connectionGeneration += 1;
    this.resetProtocolState();
    return this.connectionGeneration;
  }

  cancel(disconnected = false): void {
    const wasActive = this.active;
    const prevSession = this.currentSession;
    if (disconnected) {
      // Disconnect must never write abort frames to a dead or newly reconnected transport.
      stopSessionKeepaliveLocally(prevSession);
      this.pendingSendDetection = null;
      this.connectionGeneration += 1;
    } else {
      this.abortingActiveTransfer = true;
      try {
        if (prevSession) {
          prevSession.abort();
        } else {
          this.abortPendingSendDetection();
        }
      } catch {
        /* A peer may have closed concurrently. */
      } finally {
        this.abortingActiveTransfer = false;
      }
      stopSessionKeepaliveLocally(prevSession);
    }
    if (disconnected && wasActive) {
      this.callbacks.onError("ZMODEM connection interrupted");
    }
    this.resetProtocolState();
  }

  // zmodem.js does not settle every outstanding offer or UI prompt on transport loss.
  private waitForPeer<T>(operation: Promise<T>): Promise<T> {
    return new Promise((resolve, reject) => {
      let settled = false;
      const stop = () => {
        if (settled) return;
        settled = true;
        reject(new Error("Transfer interrupted"));
      };
      this.interrupted.add(stop);
      operation.then(
        (value) => {
          this.interrupted.delete(stop);
          if (!settled) {
            settled = true;
            resolve(value);
          }
        },
        (err) => {
          this.interrupted.delete(stop);
          if (!settled) {
            settled = true;
            reject(err);
          }
        },
      );
    });
  }

  private isSessionCurrent(
    zsession: Session,
    transferGen: number,
    connGen: number,
  ): boolean {
    return (
      this.currentSession === zsession
      && this.transferGeneration === transferGen
      && this.connectionGeneration === connGen
    );
  }

  private createSentry(): Sentry {
    const boundSentryGen = ++this.sentryGeneration;
    const boundConnGen = this.connectionGeneration;
    return new Sentry({
      to_terminal: (octets: number[]) => {
        if (boundSentryGen !== this.sentryGeneration || boundConnGen !== this.connectionGeneration) {
          return;
        }
        this.callbacks.onTerminalData(new Uint8Array(octets));
      },
      sender: (octets: number[]) => {
        if (boundSentryGen !== this.sentryGeneration || boundConnGen !== this.connectionGeneration) {
          return;
        }
        this.queueSendToPeer(octets, boundSentryGen, boundConnGen);
      },
      on_retract: () => {
        if (boundSentryGen !== this.sentryGeneration || boundConnGen !== this.connectionGeneration) {
          return;
        }
        if (this.selectingSendFiles && !this.currentSession) {
          this.pendingSendDetection = null;
          return;
        }
        if (this.active) {
          stopSessionKeepaliveLocally(this.currentSession);
          this.active = false;
          this.pendingSend = [];
          this.currentSession = null;
          this.pendingSendDetection = null;
          this.clearReceiveFinalizeTimer();
          this.callbacks.onCancelPendingPrompts?.();
          this.callbacks.onStateChange("idle");
        }
      },
      on_detect: (detection) => {
        if (boundSentryGen !== this.sentryGeneration || boundConnGen !== this.connectionGeneration) {
          return;
        }
        this.resetSendQueue();
        const role = detection.get_session_role();
        if (role === "send" && this.pendingSend.length === 0) {
          this.doSelectThenConfirmSend(detection, boundConnGen);
          return;
        }

        const zsession = detection.confirm();
        const transferGen = ++this.transferGeneration;
        this.currentSession = zsession;
        if (zsession.type === "receive") {
          runZmodemReceive(this.transferHost, zsession, transferGen, boundConnGen);
        } else if (this.pendingSend.length > 0) {
          const files = this.pendingSend;
          this.pendingSend = [];
          runZmodemSendAll(this.transferHost, zsession, files, transferGen, boundConnGen);
        } else {
          this.doSelectAndSend(zsession, transferGen, boundConnGen);
        }
      },
    });
  }

  consume(data: Uint8Array): void {
    try {
      this.sentry.consume(Array.from(data));
    } catch (err) {
      this.callbacks.onError(err instanceof Error ? err.message : String(err));
      this.resetProtocolState();
    }
  }

  get isActive(): boolean {
    return this.active;
  }

  queueSend(files: ZmodemSendFile[]): void {
    this.pendingSend = files;
  }

  private resetSendQueue(): void {
    this.sendChain = Promise.resolve();
    this.sendErrorReported = false;
  }

  private resetProtocolState(): void {
    stopSessionKeepaliveLocally(this.currentSession);
    this.transferGeneration += 1;
    this.sendSelectionId += 1;
    const callbacks = Array.from(this.interrupted);
    this.interrupted.clear();
    for (const stop of callbacks) stop();
    this.callbacks.onCancelPendingPrompts?.();
    this.clearReceiveFinalizeTimer();
    this.resetSendQueue();
    this.currentSession = null;
    this.pendingSendDetection = null;
    this.selectingSendFiles = false;
    this.active = false;
    this.pendingSend = [];
    this.sentry = this.createSentry();
    this.callbacks.onStateChange("idle");
  }

  private clearReceiveFinalizeTimer(): void {
    if (this.receiveFinalizeTimer) {
      clearTimeout(this.receiveFinalizeTimer);
      this.receiveFinalizeTimer = null;
    }
  }

  private finishSession(zsession: Session, transferGen: number, connGen: number): void {
    if (!this.isSessionCurrent(zsession, transferGen, connGen)) return;
    stopSessionKeepaliveLocally(zsession);
    this.clearReceiveFinalizeTimer();
    this.currentSession = null;
    this.active = false;
    this.callbacks.onCancelPendingPrompts?.();
    this.callbacks.onStateChange("idle");
  }

  private scheduleReceiveFinalize(
    zsession: Session,
    transferGen: number,
    connGen: number,
    finalize: () => void,
  ): void {
    this.clearReceiveFinalizeTimer();
    this.receiveFinalizeTimer = setTimeout(() => {
      if (!this.isSessionCurrent(zsession, transferGen, connGen) || !this.active) return;
      finalize();
    }, RECEIVE_FINALIZE_GRACE_MS);
  }

  private queueSendToPeer(
    octets: number[],
    boundSentryGen: number,
    boundConnGen: number,
  ): void {
    if (boundSentryGen !== this.sentryGeneration || boundConnGen !== this.connectionGeneration) {
      return;
    }
    const bytes = new Uint8Array(octets);
    const selection = this.sendSelectionId;
    const transferGen = this.transferGeneration;
    const allowAfterResetOnSameConn = this.abortingActiveTransfer;
    const isStillOwned = () =>
      allowAfterResetOnSameConn
        ? boundConnGen === this.connectionGeneration
        : (
          boundSentryGen === this.sentryGeneration
          && boundConnGen === this.connectionGeneration
          && selection === this.sendSelectionId
          && transferGen === this.transferGeneration
        );

    this.sendChain = this.sendChain
      .then(() => {
        if (!isStillOwned()) return;
        return this.sender(bytes);
      })
      .catch((err: unknown) => {
        if (isStillOwned() && !this.sendErrorReported) {
          this.sendErrorReported = true;
          this.callbacks.onError(err instanceof Error ? err.message : String(err));
          this.resetProtocolState();
        }
        throw err;
      });
    void this.sendChain.catch(() => undefined);
  }

  private doSelectAndSend(zsession: Session, transferGen: number, connGen: number): void {
    const selectFiles = this.callbacks.onSelectSendFiles;
    if (!selectFiles) {
      try { zsession.abort(); } catch { /* ignore */ }
      stopSessionKeepaliveLocally(zsession);
      this.callbacks.onError("Unexpected ZMODEM send session (no file queued)");
      return;
    }

    this.active = true;
    this.callbacks.onStateChange("sending");

    void (async () => {
      let delegatedToSender = false;
      try {
        const files = await this.waitForPeer(selectFiles());
        if (!this.isSessionCurrent(zsession, transferGen, connGen)) return;
        if (!files || files.length === 0) {
          try { zsession.abort(); } catch { /* ignore */ }
          stopSessionKeepaliveLocally(zsession);
          return;
        }
        delegatedToSender = true;
        runZmodemSendAll(this.transferHost, zsession, files, transferGen, connGen);
      } catch (err) {
        if (!this.isSessionCurrent(zsession, transferGen, connGen)) return;
        try {
          zsession.abort();
        } catch {
          /* session may already be closed */
        }
        stopSessionKeepaliveLocally(zsession);
        this.callbacks.onError(err instanceof Error ? err.message : String(err));
      } finally {
        if (!delegatedToSender && this.isSessionCurrent(zsession, transferGen, connGen)) {
          this.active = false;
          this.currentSession = null;
          this.callbacks.onStateChange("idle");
        }
      }
    })();
  }

  private doSelectThenConfirmSend(detection: Detection, boundConnGen: number): void {
    this.pendingSendDetection = detection;
    if (this.selectingSendFiles) return;

    const selectFiles = this.callbacks.onSelectSendFiles;
    if (!selectFiles) {
      this.abortPendingSendDetection();
      this.callbacks.onError("Unexpected ZMODEM send session (no file queued)");
      return;
    }

    this.selectingSendFiles = true;
    const selectionId = ++this.sendSelectionId;
    this.active = true;
    this.callbacks.onStateChange("sending");

    void (async () => {
      let delegatedToSender = false;
      try {
        const files = await this.waitForPeer(selectFiles());
        if (selectionId !== this.sendSelectionId || boundConnGen !== this.connectionGeneration) {
          return;
        }

        if (!files || files.length === 0) {
          this.abortPendingSendDetection();
          return;
        }

        const zsession = this.confirmPendingSendDetection();
        if (!zsession) {
          this.callbacks.onError("Remote rz is no longer waiting for files");
          return;
        }

        const transferGen = ++this.transferGeneration;
        delegatedToSender = true;
        runZmodemSendAll(this.transferHost, zsession, files, transferGen, boundConnGen);
      } catch (err) {
        if (selectionId !== this.sendSelectionId || boundConnGen !== this.connectionGeneration) {
          return;
        }
        this.abortPendingSendDetection();
        this.callbacks.onError(err instanceof Error ? err.message : String(err));
      } finally {
        if (selectionId === this.sendSelectionId && boundConnGen === this.connectionGeneration) {
          this.selectingSendFiles = false;
          if (!delegatedToSender) {
            this.active = false;
            this.currentSession = null;
            this.callbacks.onStateChange("idle");
          }
        }
      }
    })();
  }

  private confirmPendingSendDetection(): Session | null {
    const detection = this.pendingSendDetection;
    this.pendingSendDetection = null;
    if (!detection?.is_valid()) return null;

    const zsession = detection.confirm();
    this.currentSession = zsession;
    return zsession;
  }

  private abortPendingSendDetection(): void {
    const detection = this.pendingSendDetection;
    this.pendingSendDetection = null;
    if (!detection?.is_valid()) return;
    try {
      detection.deny();
    } catch {
      /* detection may have become stale between the validity check and abort */
    }
  }
}
