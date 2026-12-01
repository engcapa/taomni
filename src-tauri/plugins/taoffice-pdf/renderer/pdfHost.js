import { MAX_EXPORTED_BYTES, originalValue } from "./pdfForms.js";

const CHUNK = 768 << 10;

function encode(bytes) {
  const parts = [];
  for (let index = 0; index < bytes.length; index += 8192) {
    parts.push(String.fromCharCode(...bytes.subarray(index, index + 8192)));
  }
  return btoa(parts.join(""));
}

export function pdfHostActions(baseline, draft, fields) {
  const { layout, values, markup, protection } = draft;
  const actions = [];
  for (const field of fields) {
    const original = originalValue(field);
    const value = values.get(field.name) ?? original;
    if (value === (baseline.values.get(field.name) ?? original)) continue;
    const input = field.type === "checkbox" ? { type: "check", value }
      : field.type === "combobox" || field.type === "listbox" ? { type: "choice", value: [value] }
        : { type: "text", value };
    actions.push({ type: "field", name: field.name, value: input });
  }
  for (const { number, rotation } of layout) {
    const savedCount = baseline.markup.get(number)?.length ?? 0;
    for (const annotation of (markup.get(number) ?? []).slice(savedCount)) {
      actions.push({ type: "annotate", pageId: number, ...annotation });
    }
    const previous = baseline.layout.find((page) => page.number === number)?.rotation ?? 0;
    const degrees = (rotation - previous + 360) % 360;
    if (degrees) actions.push({ type: "rotate", pageId: number, degrees });
  }
  const retained = new Set(layout.map(({ number }) => number));
  const order = baseline.layout.filter(({ number }) => retained.has(number)).map(({ number }) => number);
  const removed = baseline.layout.filter(({ number }) => !retained.has(number)).map(({ number }) => number);
  if (removed.length) actions.push({ type: "removePages", pageIds: removed });
  layout.forEach(({ number }, index) => {
    if (order[index] !== number) {
      actions.push({ type: "move", pageId: number, index });
      order.splice(order.indexOf(number), 1);
      order.splice(index, 0, number);
    }
  });
  if (protection?.sanitize) actions.push({ type: "sanitize" });
  if (protection?.redact) actions.push({ type: "applyRedactions" });
  return actions;
}

export async function openPdfHost(api, { original, password, name, signal }) {
  const id = crypto.randomUUID();
  const options = { signal };
  const call = (method, input) => api.invoke("pdf/" + method, { id, ...input }, options);
  const deferred = api.deferCleanup?.("pdf/close", { id });
  const close = () => {
    if (deferred) deferred();
    else void api.invoke("pdf/close", { id }).catch(() => {});
  };
  try {
    await call("begin", { size: original.byteLength });
    for (let offset = 0; offset < original.byteLength; offset += CHUNK) {
      await call("append", { offset, data: encode(original.subarray(offset, offset + CHUNK)) });
    }
    const info = await call("open", { name, ...(password ? { password } : {}) });
    return { info, close, ...pdfHostSnapshots(call, info.revision) };
  } catch (failure) {
    close();
    throw failure;
  }
}

function pdfHostSnapshots(call, initialRevision) {
  let revision = initialRevision;
  let candidate = null;

  async function prepare(actions, draftRevision) {
    if (candidate?.draftRevision !== draftRevision) {
      if (candidate?.applied) revision = (await call("history", { revision, redo: false })).revision;
      candidate = null;
      const before = revision;
      if (actions.length) revision = (await call("apply", { revision, actions })).revision;
      candidate = {
        draftRevision, applied: before !== revision,
        key: { revision, snapshotId: crypto.randomUUID() }, bytes: null,
      };
    }
    return candidate;
  }

  return {
    async snapshot(actions, draftRevision) {
      const prepared = await prepare(actions, draftRevision);
      if (!prepared.bytes) prepared.bytes = await readPdfSnapshot(call, prepared.key);
      return prepared.bytes;
    },
    async extract(actions, draftRevision, pageIds) {
      await prepare(actions, draftRevision);
      const key = { revision, snapshotId: crypto.randomUUID() };
      try {
        const { size } = await call("extract", { ...key, pageIds });
        return await readPdfChunks(call, key, size);
      } finally {
        await call("releaseExtract", key).catch(() => {});
      }
    },
    async markSaved() {
      await call("markSaved", candidate.key);
      candidate = null;
    },
  };
}

async function readPdfSnapshot(call, key) {
  const { size } = await call("snapshot", key);
  return readPdfChunks(call, key, size);
}

async function readPdfChunks(call, key, size) {
  if (!Number.isSafeInteger(size) || size <= 0 || size > MAX_EXPORTED_BYTES) {
    throw new Error("The PDF exceeded the write budget.");
  }
  const bytes = new Uint8Array(size);
  for (let offset = 0; offset < size; offset += CHUNK) {
    const { data } = await call("readChunk", { ...key, offset });
    const chunk = atob(data);
    if (chunk.length !== Math.min(CHUNK, size - offset)) throw new Error("The PDF snapshot was incomplete.");
    for (let index = 0; index < chunk.length; index++) bytes[offset + index] = chunk.charCodeAt(index);
  }
  return bytes;
}
