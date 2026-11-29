import { checkedSlideStructure, STRUCTURE_EDIT } from "./presentationStructure.js";
import { MAX_SLIDES, openPresentation, savePresentationCopy } from "./presentationPackage.js";
import { editSlidesInWorker } from "./presentationStructureWorker.js";

const { React } = globalThis.__taomniHost;

export function draftPresentation(base, edits) {
  return edits.get(STRUCTURE_EDIT) ?? base;
}

export function useSlideStructure({ draft, edits, presentation, slide, paused, active, permitted, focusSelection, label }) {
  const current = React.useRef(null);
  const task = React.useRef(null);
  const [pending, setPending] = React.useState(false);
  const [error, setError] = React.useState("");
  React.useLayoutEffect(() => { current.current = { revision: draft.revision, active, paused, slide }; });
  React.useEffect(() => () => { task.current?.abort(); }, []);

  async function change(type, layout) {
    if (!active || paused || draft.saving || !permitted || task.current
      || (type === "delete" ? presentation.slides.length < 2 : presentation.slides.length >= MAX_SLIDES)) return;
    const revision = draft.revision;
    const controller = new AbortController();
    task.current = controller;
    const trigger = document.activeElement;
    setError("");
    setPending(true);
    try {
      const bytes = savePresentationCopy(presentation, edits);
      const before = openPresentation(bytes, presentation.parts);
      const command = { type, index: before.slides.findIndex(({ path }) => path === slide), layout };
      const candidate = await editSlidesInWorker(bytes, command, controller.signal);
      const result = checkedSlideStructure(before, candidate, command);
      if (controller.signal.aborted) return;
      if (revision !== current.current.revision || current.current.paused) {
        throw new Error(label("幻灯片已更改，请重试。", "The presentation changed. Retry the slide operation."));
      }
      if (draft.replaceEdits(new Map([[STRUCTURE_EDIT, result.presentation]])) && current.current.slide === slide) {
        focusSelection(result.selection, current.current.active && document.activeElement === trigger);
      }
    } catch (failure) {
      if (!controller.signal.aborted) setError(failure.message ?? String(failure));
    } finally {
      if (!controller.signal.aborted) {
        task.current = null;
        setPending(false);
      }
    }
  }
  return { pending, error, change };
}
