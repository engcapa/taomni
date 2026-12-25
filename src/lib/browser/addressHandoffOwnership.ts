import type { BrowserStoreState } from "../../stores/browserStore";

type Location = Pick<BrowserStoreState, "windowLabel" | "groupId" | "mountId" | "leaseId" | "epoch">;
type State = Location & Pick<BrowserStoreState, "addressDrafts">;
type Drafts = BrowserStoreState["addressDrafts"];
export type OutboundDraftOwner = Location & { active: boolean };

// Keys are existing immutable renderer draft maps. A mark contains no text
// and cannot survive an edit, a different mount/lease, or an acknowledged move.
const outgoing = new WeakMap<Drafts, Map<string, OutboundDraftOwner>>();

export function draftLocation(state: Location): Location {
  const { windowLabel, groupId, mountId, leaseId, epoch } = state;
  return { windowLabel, groupId, mountId, leaseId, epoch };
}

export function sameDraftLocation(a: Location, b: Location): boolean {
  return !!a.leaseId && !!a.mountId && !!a.groupId && !!a.windowLabel && Number.isSafeInteger(a.epoch) && a.epoch > 0
    && a.leaseId === b.leaseId && a.epoch === b.epoch
    && a.mountId === b.mountId && a.groupId === b.groupId && a.windowLabel === b.windowLabel;
}

export function markOutgoingDrafts(state: State, ids: string[]): OutboundDraftOwner {
  const token = { ...draftLocation(state), active: true };
  if (ids.length) {
    const marks = outgoing.get(state.addressDrafts) ?? new Map<string, OutboundDraftOwner>();
    for (const id of ids) marks.set(id, token);
    outgoing.set(state.addressDrafts, marks);
  }
  return token;
}

// Preserve marks for untouched tabs only. Even writing the identical text
// is a new local edit; an earlier acknowledgment may never clear it.
export function carryUneditedDraftMarks(before: Drafts, after: Drafts, editedId: string): void {
  const marks = outgoing.get(before);
  if (!marks) return;
  const retained = new Map<string, OutboundDraftOwner>();
  for (const [id, owner] of marks) {
    if (id !== editedId && owner.active) retained.set(id, owner);
  }
  if (retained.size) outgoing.set(after, retained);
}

export function stillOwnsOutgoingDraft(state: State, id: string, token: OutboundDraftOwner): boolean {
  return token.active && sameDraftLocation(state, token) && outgoing.get(state.addressDrafts)?.get(id) === token;
}

// The caller has already taken the *new* handoff from Core using the original
// destination lease. This decides only whether a newer local edit wins.
export function mayAdoptIncomingDraft(state: State, id: string): boolean {
  if (state.addressDrafts[id] === undefined) return true;
  const token = outgoing.get(state.addressDrafts)?.get(id);
  return !!token && stillOwnsOutgoingDraft(state, id, token);
}
