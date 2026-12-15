import { isCraftBuffer } from "./craftSave.js";
import { createDocumentCheckpoint, createDraftTimer } from "../documentCheckpoint.js";
import { MAX_OFFICE_BYTES } from "../taofficeLimits.ts";

export function createCraftDrafts(source, send, report) {
  const checkpoint = createDocumentCheckpoint({ lease: source.drafts, recovered: source.recovered });
  const requests = new Map();
  const timer = createDraftTimer();

  function serialize(engine, settle) {
    if (!engine) throw new Error("The editor has not identified this document.");
    const requestId = crypto.randomUUID();
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => {
        requests.delete(requestId);
        reject(new Error("The editor did not return a draft."));
      }, 15000);
      requests.set(requestId, { resolve, reject, timeout, engine, settle });
      send({ type: "draftSnapshot", requestId, docUid: engine.docUid, epoch: engine.epoch, settle });
    });
  }

  function receive(data) {
    const request = requests.get(data.requestId);
    if (!request) return;
    requests.delete(data.requestId);
    clearTimeout(request.timeout);
    if (data.type === "draftUnavailable") {
      const failure = new Error(data.message || "The document changed before the draft was captured.");
      failure.retryOnEdit = data.reason === "editing" || data.reason === "stale";
      request.reject(failure);
    } else if (data.docUid !== request.engine.docUid || !Number.isSafeInteger(data.epoch)
      || (request.settle ? data.epoch < request.engine.epoch : data.epoch !== request.engine.epoch)
      || !isCraftBuffer(data.bytes) || !data.bytes.byteLength || data.bytes.byteLength > MAX_OFFICE_BYTES) {
      request.reject(new Error("The editor returned an invalid draft snapshot."));
    } else {
      request.resolve(new Uint8Array(data.bytes));
    }
  }

  function persist(revision, engine, settle = false) {
    const operations = revision === source.recovered?.revision ? source.recovered.operations : 1;
    return checkpoint.persist(revision, operations, () => serialize(engine, settle));
  }

  return {
    receive, persist, cancel: timer.cancel, flush: checkpoint.flush, acknowledge: checkpoint.acknowledge,
    schedule(revision, engine) {
      timer.schedule(() => {
        void persist(revision, engine).then(() => report("")).catch((error) => {
          if (!error.retryOnEdit) report(error.message ?? String(error));
        });
      });
    },
    discard(current) {
      timer.cancel();
      return checkpoint.discard({ discover: true, current });
    },
    close() {
      timer.cancel();
      checkpoint.close();
      for (const { reject, timeout } of requests.values()) {
        clearTimeout(timeout);
        reject(new DOMException("This document closed.", "AbortError"));
      }
      requests.clear();
    },
  };
}
