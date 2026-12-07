import { MAX_PROJECT_BYTES } from "./projectXml.js";

const CHUNK_BYTES = 768 * 1024;
const MAX_MPP_BYTES = 32 * 1024 * 1024;

function encodeBlock(bytes) {
  const parts = [];
  for (let index = 0; index < bytes.length; index += 8192) {
    parts.push(String.fromCharCode(...bytes.subarray(index, index + 8192)));
  }
  return btoa(parts.join(""));
}

function validateSize(size, maxOutput) {
  if (!Number.isSafeInteger(size) || size < 1 || size > maxOutput) {
    throw new Error("The converted Project file has an invalid size.");
  }
}

async function convertViaTransfer(api, token, release, signal, method, maxOutput) {
  try {
    signal.throwIfAborted();
    const { size } = await api.invoke(method, { token }, { signal });
    validateSize(size, maxOutput);
    const output = await api.transfer.read(token, maxOutput, signal);
    if (output.byteLength !== size) {
      throw new Error("The converted Project file is incomplete.");
    }
    signal.throwIfAborted();
    return output;
  } finally {
    release();
  }
}

async function convert(api, file, signal, method, maxOutput) {
  const id = crypto.randomUUID();
  const options = { signal };
  const release = api.deferCleanup?.("project/close", { id });
  try {
    await api.invoke("project/begin", { id, size: file.size }, options);
    for (let offset = 0; offset < file.size; offset += CHUNK_BYTES) {
      const block = new Uint8Array(await file.slice(offset, offset + CHUNK_BYTES).arrayBuffer());
      signal.throwIfAborted();
      await api.invoke("project/append", { id, offset, data: encodeBlock(block) }, options);
    }
    const { size } = await api.invoke(method, { id }, options);
    validateSize(size, maxOutput);
    const xml = new Uint8Array(size);
    for (let offset = 0; offset < size; offset += CHUNK_BYTES) {
      const { data } = await api.invoke("project/read", { id, offset }, options);
      const block = atob(data);
      if (block.length !== Math.min(CHUNK_BYTES, size - offset)) {
        throw new Error("The converted Project file is incomplete.");
      }
      for (let index = 0; index < block.length; index++) xml[offset + index] = block.charCodeAt(index);
    }
    signal.throwIfAborted();
    return xml;
  } finally {
    if (release) release();
    else void api.invoke("project/close", { id }).catch(() => {});
  }
}

export async function readProject(api, source, signal) {
  if (source.extension === "mpp") throw new Error("MPP is available as an export format.");
  if (source.extension === "mpx" && api.transfer && source.stageTransferInput) {
    const staged = await source.stageTransferInput();
    if (staged.size > MAX_PROJECT_BYTES) {
      staged.release();
      throw new Error("Project preview is limited to 512 MiB.");
    }
    return convertViaTransfer(api, staged.token, staged.release, signal, "project/convert-file", MAX_PROJECT_BYTES);
  }
  const file = await source.read();
  signal.throwIfAborted();
  if (file.size > MAX_PROJECT_BYTES) throw new Error("Project preview is limited to 512 MiB.");
  if (source.extension !== "mpx") return new Uint8Array(await file.arrayBuffer());
  if (api.transfer) {
    const input = new Uint8Array(await file.arrayBuffer());
    signal.throwIfAborted();
    const { token } = await api.transfer.write(input, MAX_PROJECT_BYTES, signal);
    return convertViaTransfer(api, token, () => api.transfer.release(token), signal, "project/convert-file", MAX_PROJECT_BYTES);
  }
  return convert(api, file, signal, "project/convert", MAX_PROJECT_BYTES);
}

export async function exportMpp(api, project, signal) {
  if (api.transfer) {
    const bytes = new TextEncoder().encode(project.xml);
    if (bytes.byteLength > MAX_PROJECT_BYTES) throw new Error("Project preview is limited to 512 MiB.");
    const { token } = await api.transfer.write(bytes, MAX_PROJECT_BYTES, signal);
    return convertViaTransfer(api, token, () => api.transfer.release(token), signal, "project/export-mpp-file", MAX_MPP_BYTES);
  }
  return convert(api, new Blob([project.xml]), signal, "project/export-mpp", MAX_MPP_BYTES);
}
