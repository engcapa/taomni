import { checkedSlideStructure, STRUCTURE_EDIT } from "./presentationStructure.js";
import { MAX_SLIDES, openPresentation, savePresentationCopy } from "./presentationPackage.js";
import { editSlidesInWorker } from "./presentationStructureWorker.js";
import { checkedCanvasShapeInsertion } from "./presentationTextBoxes.js";
import { checkedCanvasPictureInsertion, readSlidePicture } from "./presentationPictures.js";
import { slideHiddenKey } from "./presentationVisibility.js";

const { React } = globalThis.__taomniHost;

export function draftPresentation(base, edits) {
  const structure = edits.get(STRUCTURE_EDIT) ?? base;
  const slides = structure.slides.map((slide) => {
    const hidden = edits.get(slideHiddenKey(slide.path));
    return hidden === undefined ? slide : { ...slide, hidden };
  });
  return slides.some((slide, index) => slide !== structure.slides[index]) ? { ...structure, slides } : structure;
}

export function useSlideStructure({ draft, edits, presentation, slide, paused, active, permitted, permitCanvasEdits, focusSelection, label }) {
  const current = React.useRef(null);
  const task = React.useRef(null);
  const [pending, setPending] = React.useState(false);
  const [error, setError] = React.useState("");
  React.useLayoutEffect(() => { current.current = { revision: draft.revision, active, paused, slide }; });
  React.useEffect(() => () => { task.current?.abort(); }, []);

  async function change(type, option) {
    const textBox = type === "textBox";
    const insertPicture = type === "picture";
    const object = textBox || type === "shape" || insertPicture;
    if (!active || paused || draft.saving || task.current || (object ? !permitCanvasEdits : !permitted)) return;
    if (!object && (type === "delete" ? presentation.slides.length < 2 : presentation.slides.length >= MAX_SLIDES)) return;
    const revision = draft.revision;
    const controller = new AbortController();
    task.current = controller;
    const trigger = document.activeElement;
    setError("");
    setPending(true);
    try {
      const bytes = savePresentationCopy(presentation, edits);
      const before = openPresentation(bytes, presentation.parts);
      const picture = insertPicture ? await readSlidePicture(option) : undefined;
      controller.signal.throwIfAborted();
      const command = { type, index: before.slides.findIndex(({ path }) => path === slide),
        ...(insertPicture ? { picture } : object ? { name: option } : { layout: option }) };
      const candidate = await editSlidesInWorker(bytes, command, controller.signal);
      const result = insertPicture ? checkedCanvasPictureInsertion(before, candidate, command.index, picture)
        : object ? checkedCanvasShapeInsertion(before, candidate, command.index, textBox)
        : checkedSlideStructure(before, candidate, command);
      if (controller.signal.aborted) return;
      if (revision !== current.current.revision || current.current.paused) {
        throw new Error(label("幻灯片已更改，请重试。", "The presentation changed. Retry the slide operation."));
      }
      if (draft.replaceEdits(new Map([[STRUCTURE_EDIT, result.presentation]])) && current.current.slide === slide) {
        focusSelection(result.selection, current.current.active && document.activeElement === trigger, result.shapeId, textBox);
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
