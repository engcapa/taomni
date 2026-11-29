import { editSlideStructure } from "./presentationStructureEngine.js";

self.onmessage = async ({ data }) => {
  try {
    const bytes = await editSlideStructure(new Uint8Array(data.wasm), new Uint8Array(data.bytes), data.command);
    const buffer = bytes.slice().buffer;
    self.postMessage({ bytes: buffer }, [buffer]);
  } catch (failure) {
    self.postMessage({ error: failure?.message ?? String(failure) });
  }
};
