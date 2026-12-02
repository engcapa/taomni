import { docxPreviewBytes, MAX_DOCX_BYTES, WORD_BODY_STRUCTURE, saveWordDocument, wordFormatEngineCheckpoint, wordFormatEngineInput } from "./docxPackage.js";
import { openWordEngine } from "./openWordEngine.js";

const { React } = globalThis.__taomniHost;

export function useWordFormatEngine(originalDocument) {
  const session = React.useRef(null);
  const queue = React.useRef(Promise.resolve());
  const candidates = React.useRef(new WeakMap());
  const revision = React.useRef(0);
  const lifetime = React.useRef(null);
  const [kind, setKind] = React.useState(null);

  React.useLayoutEffect(() => {
    const controller = new AbortController();
    lifetime.current = controller.signal;
    return () => {
      controller.abort();
      session.current = null;
    };
  }, []);

  function enqueue(operation) {
    const signal = lifetime.current;
    const response = queue.current.then(async () => {
      if (signal.aborted) return null;
      try {
        return await operation(async () => {
          session.current ??= openWordEngine(signal);
          return await session.current;
        });
      } catch {
        return null;
      }
    });
    queue.current = response;
    return response;
  }

  function prepare(document, edits, operation, changed) {
    const current = ++revision.current;
    const signal = lifetime.current;
    const checkpoint = changed.get(WORD_BODY_STRUCTURE);
    const candidate = enqueue(async (open) => {
      const input = wordFormatEngineInput(document, edits, operation);
      if (!input) return null;
      const worker = await open();
      const output = await worker.format(input.bytes, input.operation);
      return output && wordFormatEngineCheckpoint(input, checkpoint, output);
    }).then((output) => {
      if (current === revision.current && !signal.aborted) {
        setKind(output ? "betteroffice" : "compatibility");
      }
      return output;
    });
    candidates.current.set(checkpoint, candidate);
  }

  async function write(edits) {
    const snapshot = edits.get(WORD_BODY_STRUCTURE);
    const body = snapshot && await candidates.current.get(snapshot);
    return saveWordDocument(originalDocument, body ? new Map(edits).set(WORD_BODY_STRUCTURE, body) : edits);
  }

  function paginate(edits, cjk, current) {
    return enqueue(async (open) => {
      if (!current()) return null;
      const bytes = edits.size ? docxPreviewBytes(originalDocument, edits) : originalDocument.bytes;
      if (bytes.length > MAX_DOCX_BYTES) return null;
      const worker = await open();
      return current() ? worker.paginate(bytes, cjk) : null;
    });
  }

  return { prepare, write, kind, paginate };
}
