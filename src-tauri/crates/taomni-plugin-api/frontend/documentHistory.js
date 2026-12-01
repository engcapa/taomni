// Session revisions are monotonic. The history position identifies the content
// so undo can return to the saved position without reusing an IPC revision.
export function createDocumentHistory(equals, initial, limit = 64) {
  let saved = initial;
  let entries = [initial];
  let position = 0;
  let revision = 0;

  function snapshot() {
    return { value: entries[position], revision };
  }

  function change(value) {
    if (equals(entries[position], value)) return false;
    entries = [...entries.slice(0, position + 1), value].slice(-(limit + 1));
    position = entries.length - 1;
    revision++;
    return true;
  }

  function move(delta) {
    const next = position + delta;
    if (next < 0 || next >= entries.length) return false;
    position = next;
    revision++;
    return true;
  }

  return {
    snapshot,
    change,
    undo: () => move(-1),
    redo: () => move(1),
    get canUndo() { return position > 0; },
    get canRedo() { return position + 1 < entries.length; },
    get dirty() { return !equals(entries[position], saved); },
    acknowledge(snapshot) { saved = snapshot.value; },
    discard() {
      if (!equals(entries[position], saved)) revision++;
      entries = [saved];
      position = 0;
    },
  };
}
