const DRAFT_IDLE_MS = 1500;
const DRAFT_MAX_WAIT_MS = 5000;

export function createDraftTimer() {
  let idleTimer;
  let deadlineTimer;
  let pending;

  function cancel() {
    clearTimeout(idleTimer);
    clearTimeout(deadlineTimer);
    idleTimer = undefined;
    deadlineTimer = undefined;
    pending = undefined;
  }

  function write() {
    const saveLatest = pending;
    cancel();
    saveLatest?.();
  }

  return {
    schedule(saveLatest) {
      pending = saveLatest;
      clearTimeout(idleTimer);
      idleTimer = setTimeout(write, DRAFT_IDLE_MS);
      deadlineTimer ??= setTimeout(write, DRAFT_MAX_WAIT_MS);
    },
    cancel,
  };
}

// An editor with its own history can use this writer without replacing its
// engine revision or making a second undo stack.
export function createDocumentCheckpoint({ lease, recovered, serialize }) {
  let active = true;
  let candidate;
  let pending;
  let retained = recovered;

  function bytes(revision, read = serialize) {
    if (candidate?.revision === revision) return candidate.result;
    const result = Promise.resolve().then(() => read(revision)).catch((error) => {
      if (candidate?.result === result) candidate = undefined;
      throw error;
    });
    candidate = { revision, result };
    return result;
  }

  function flush() {
    return pending?.result.catch(() => {});
  }

  function persist(revision, operations, read, protection) {
    if (!active || !lease) return Promise.resolve(false);
    if (retained && retained.draftId === lease.id && retained.revision === revision) return Promise.resolve(true);
    if (pending?.revision === revision) return pending.result;
    const preceding = flush();
    // Capture the source at the requested engine revision even while an older
    // write awaits its receipt.
    const snapshot = bytes(revision, read);
    const result = (async () => {
      const [data] = await Promise.all([snapshot, preceding]);
      if (!active) return false;
      const receipt = protection ? await lease.persist(revision, operations, data, protection)
        : await lease.persist(revision, operations, data);
      if (receipt.draftId !== lease.id || receipt.revision !== revision || receipt.bytes !== data.byteLength) {
        throw new Error("The draft acknowledgement did not match.");
      }
      retained = receipt;
      return active;
    })().finally(() => {
      if (pending?.result === result) pending = undefined;
    });
    pending = { revision, result };
    return result;
  }

  async function discard({ discover = false, current = () => true } = {}) {
    if (!lease) return;
    await flush();
    if (!active || !current()) return;
    const version = discover ? (await lease.list()).find((entry) => entry.draftId === lease.id)?.version : retained;
    if (!active || !current() || !version) return;
    const removed = await lease.discard(version.draftId, version.revision);
    if (!removed && discover) throw new Error("The draft revision changed.");
    if (retained === version || (retained?.draftId === version.draftId && retained.revision === version.revision)) {
      retained = undefined;
    }
  }

  return {
    bytes, flush, persist, discard,
    acknowledge(revision) {
      if (retained?.revision <= revision) retained = undefined;
    },
    close() {
      active = false;
      candidate = undefined;
    },
  };
}
