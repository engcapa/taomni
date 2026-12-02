import { createYrsSession, saveYrsDocx } from "@betteroffice/docx/yrs";
import { editWasmState } from "taoffice-docx-edit-wasm";
import { paginateWord } from "./wordPaginationWorker.js";

async function format(input, operation) {
  const session = await createYrsSession();
  try {
    session.openDocx(new Uint8Array(input), true);
    const story = "body";
    const view = "accepted";
    const paragraphs = session.readParagraphs({ story, view });
    if (!paragraphs.ok || paragraphs.paragraphs.length !== operation.paragraphs.length
      || paragraphs.paragraphs.some((paragraph, index) => paragraph.text !== operation.paragraphs[index])) return null;
    const { paraId, text } = paragraphs.paragraphs[operation.position];
    const setValue = operation.mark === "color"
      ? (operation.value === "auto" ? null : { rgb: operation.value.slice(1).toUpperCase() })
      : (operation.value ?? operation.enabled);
    const step = typeof operation.styleId === "string"
      ? { op: "setParagraphStyle", target: { story, paraId }, styleId: operation.styleId }
      : { op: "formatText", target: { kind: "range", story, view,
        start: { paraId, offset: operation.start }, end: { paraId, offset: operation.end } },
      set: { [operation.mark]: setValue }, expect: { text: text.slice(operation.start, operation.end) } };
    const edited = session.applyEdits({ expectVersion: paragraphs.version, steps: [step] });
    if (!edited.ok || !edited.applied) return null;
    const saved = await saveYrsDocx(session, { updateModifiedDate: false });
    return saved.conflicts?.length ? null : new Uint8Array(saved.bytes).slice().buffer;
  } finally {
    session.destroy();
  }
}

self.onmessage = async ({ data }) => {
  const { id, bytes, wasm, operation, pageFonts } = data;
  try {
    if (wasm) await editWasmState.preload(wasm);
    const output = operation ? await format(bytes, operation) : await paginateWord(bytes, pageFonts);
    self.postMessage({ id, output }, output instanceof ArrayBuffer ? [output] : []);
  } catch {
    self.postMessage({ id, output: null });
  }
};
