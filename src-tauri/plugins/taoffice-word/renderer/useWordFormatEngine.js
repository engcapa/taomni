import { WORD_BODY_STRUCTURE, saveDocxCopy, wordFormatEngineCheckpoint, wordFormatEngineInput } from "./docxPackage.js";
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

  function prepare(document, edits, operation, changed) {
    const current = ++revision.current;
    const signal = lifetime.current;
    const checkpoint = changed.get(WORD_BODY_STRUCTURE);
    const candidate = queue.current.then(async () => {
      try {
        signal.throwIfAborted();
        const input = wordFormatEngineInput(document, edits, operation);
        if (!input) return null;
        session.current ??= openWordEngine(signal);
        const worker = await session.current;
        const output = await worker.format(input.bytes, input.operation);
        return output && wordFormatEngineCheckpoint(input, checkpoint, output);
      } catch {
        return null;
      }
    }).then((output) => {
      if (current === revision.current && !signal.aborted) {
        setKind(output ? "betteroffice" : "compatibility");
      }
      return output;
    });
    candidates.current.set(checkpoint, candidate);
    queue.current = candidate;
  }

  async function write(edits) {
    const snapshot = edits.get(WORD_BODY_STRUCTURE);
    const body = snapshot && await candidates.current.get(snapshot);
    return saveDocxCopy(originalDocument, body ? new Map(edits).set(WORD_BODY_STRUCTURE, body) : edits);
  }

  return { prepare, write, kind };
}
