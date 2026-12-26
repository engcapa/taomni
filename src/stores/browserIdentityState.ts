/**
 * Identity slice for the browser UI store (DEC-01 / TASK-P0).
 *
 * Separated from `browserStore.ts` to keep the store file within the source
 * size limit. Activation never clears or optimistically replaces the current
 * snapshot/binding while the target context initializes; a failure keeps the
 * previous lease, snapshot and window operable.
 */
import {
  browserIdentityActivate,
  browserIdentityApply,
  browserIdentityList,
  type BrowserBinding,
  type BrowserIdentityChangeEvent,
  type IdentityAction,
  type IdentityActivateResult,
  type IdentityApplyResult,
  type IdentityDirectorySnapshot,
} from "../lib/ipc/browserIdentity";
import {
  nextBrowserRequestId,
  toBrowserError,
  type BrowserError,
  type BrowserFindDelta,
  type BrowserSnapshot,
} from "../lib/ipc/browser";

export interface BrowserIdentityFields {
  identityDirectory: IdentityDirectorySnapshot | null;
  identityRevision: number;
  identityBinding: BrowserBinding | null;
  identitySwitch: { requestId: string; targetIdentityId: string } | null;
  identityError: BrowserError | null;
}

export interface BrowserIdentityActions {
  refreshIdentityList: () => Promise<IdentityDirectorySnapshot | null>;
  applyIdentityAction: (
    action: IdentityAction,
    options?: { expectedRevision?: number; requestId?: string; impactToken?:string },
  ) => Promise<IdentityApplyResult>;
  activateIdentity: (
    identityId: string,
    options?: { requestId?: string },
  ) => Promise<IdentityActivateResult | null>;
  acceptCoreIdentitySwitch: (note: import("../lib/ipc/browserIdentity").RouteNotice)=>void;
  applyIdentityChangeEvent: (event: BrowserIdentityChangeEvent | number) => void;
}

export interface BrowserIdentityState extends BrowserIdentityFields, BrowserIdentityActions {}

export interface BrowserIdentityHostState extends BrowserIdentityFields {
  status: "idle" | "mounting" | "ready" | "error";
  mountId: string | null;
  leaseId: string | null;
  epoch: number;
  groupId: string | null;
  windowLabel: string | null;
  revision: number;
  snapshot: BrowserSnapshot | null;
  find: BrowserFindDelta | null;
  pendingRestoreDismissed: boolean;
  panel?: import("./browserStore").BrowserPanel;
  notices?: import("./browserStore").BrowserNoticeItem[];
  bookmarkDialog?: import("./browserStore").BrowserBookmarkDialogState | null;
  clearDialogOpen?: boolean;
}

interface IdentityBridge {
  get: () => BrowserIdentityHostState;
  set: (partial: Partial<BrowserIdentityHostState>) => void;
}

export function initialIdentityState(): BrowserIdentityFields {
  return {
    identityDirectory: null,
    identityRevision: 0,
    identityBinding: null,
    identitySwitch: null,
    identityError: null,
  };
}

export function createBrowserIdentityActions({ get, set }: IdentityBridge): BrowserIdentityActions {
  const actions: BrowserIdentityActions = {
    acceptCoreIdentitySwitch({previousLeaseId,activation}) {
      const state=get(), b=activation.binding;
      if(state.status!=="ready"||state.leaseId!==previousLeaseId||state.mountId!==b.mountId||state.windowLabel!==b.windowLabel||state.identityBinding?.generation!==b.generation)return;
      set({leaseId:b.leaseId,epoch:b.epoch,groupId:b.groupId,identityBinding:b,snapshot:activation.snapshot,revision:activation.snapshot.revision,find:null,panel:null,notices:[],bookmarkDialog:null,clearDialogOpen:false,pendingRestoreDismissed:activation.snapshot.pendingRestore?.promptDismissed??false,identitySwitch:null,identityError:null});
    },
    async refreshIdentityList() {
      if(get().identityBinding?.context.kind==="private")return null;
      const directory = await browserIdentityList();
      const latest = get();
      if (directory.revision < latest.identityRevision) return latest.identityDirectory;
      set({
        identityDirectory: directory,
        identityRevision: directory.revision,
      });
      return directory;
    },

    async applyIdentityAction(action, options = {}) {
      const expectedRevision = options.expectedRevision ?? get().identityRevision;
      const result = await browserIdentityApply({
        ...(options.requestId ? { requestId: options.requestId } : {}),
        expectedRevision,
        impactToken:options.impactToken,
        action,
      });
      if (result.conflict) {
        // A conflict requires re-reading the directory instead of guessing.
        try {
          await actions.refreshIdentityList();
        } catch {
          const latest = get();
          if (result.directory.revision >= latest.identityRevision) {
            set({
              identityDirectory: result.directory,
              identityRevision: result.directory.revision,
            });
          }
        }
        return result;
      }
      if (result.accepted) {
        const latest = get();
        if (result.directory.revision >= latest.identityRevision) {
          set({
            identityDirectory: result.directory,
            identityRevision: result.directory.revision,
          });
        }
      }
      return result;
    },

    async activateIdentity(identityId, options = {}) {
      const state = get();
      if (state.status !== "ready" || !state.leaseId || !state.snapshot || state.identitySwitch) return null;
      const mountId = state.mountId ?? state.identityBinding?.mountId;
      if (!mountId) return null;
      const requestId = options.requestId ?? nextBrowserRequestId("activate");
      const capturedLeaseId = state.leaseId;
      const capturedEpoch = state.epoch;
      set({
        identitySwitch: { requestId, targetIdentityId: identityId },
        identityError: null,
      });
      try {
        const result = await browserIdentityActivate({ requestId, identityId, mountId });
        const latest = get();
        if (
          latest.status !== "ready"
          || latest.leaseId !== capturedLeaseId
          || latest.epoch !== capturedEpoch
        ) {
          if (latest.identitySwitch?.requestId === requestId) set({ identitySwitch: null });
          return null;
        }
        set({
          status: "ready",
          mountId: result.binding.mountId,
          leaseId: result.binding.leaseId,
          epoch: result.binding.epoch,
          groupId: result.binding.groupId,
          windowLabel: result.binding.windowLabel || latest.windowLabel,
          identityBinding: result.binding,
          snapshot: result.snapshot,
          revision: result.snapshot.revision,
          find: null,
          panel: null,
          notices: [],
          bookmarkDialog: null,
          clearDialogOpen: false,
          pendingRestoreDismissed: result.snapshot.pendingRestore?.promptDismissed ?? false,
          identitySwitch: null,
          identityError: null,
        });
        return result;
      } catch (error) {
        const browserError = toBrowserError(error);
        const latest = get();
        if (latest.identitySwitch?.requestId === requestId) {
          // Keep the original binding, snapshot, lease and downloads untouched.
          set({ identitySwitch: null, identityError: browserError });
        }
        throw browserError;
      }
    },

    applyIdentityChangeEvent(event) {
      const revision = typeof event === "number" ? event : event?.revision;
      if (typeof revision !== "number" || !Number.isFinite(revision)) return;
      const state = get();
      if (state.status !== "ready" || !state.leaseId || !state.identityBinding) return;
      if (state.identityBinding.leaseId !== state.leaseId) return;
      if (
        state.identityBinding.windowLabel
        && state.windowLabel
        && state.identityBinding.windowLabel !== state.windowLabel
      ) {
        return;
      }
      // Duplicate or older revisions never mutate observable state.
      if (revision <= state.identityRevision) return;
      // Only the revision is delivered; sequential and gap events re-read the
      // authoritative directory snapshot.
      void actions.refreshIdentityList().catch(() => undefined);
    },
  };
  return actions;
}
