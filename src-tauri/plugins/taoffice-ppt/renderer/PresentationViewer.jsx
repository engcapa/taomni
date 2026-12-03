export { createDocument } from "./createPresentation.js";

import { ChevronLeft, ChevronRight, LayoutTemplate, Square, TextCursorInput } from "lucide-react";
import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { DocumentRibbon, documentHistoryShortcut } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentRibbon.jsx";
import { DocumentSaveConflict } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentSaveConflict.jsx";
import { useDocumentDraft } from "../../../crates/taomni-plugin-api/frontend/documentDraft.js";
import { MAX_PRESENTATION_BYTES, MAX_SLIDES, openPresentation, presentationPreviewBytes, savePresentationCopy } from "./presentationPackage.js";
import { convertLegacyPresentation } from "./legacyPresentation.js";
import { MAX_SLIDE_TEXT } from "./slideText.js";
import { replaceStyledSlideText, slideEditText } from "./slideTextFormat.js";
import { useSlideTextCommands } from "./SlideTextCommands.jsx";
import { NewPresentation } from "./NewPresentation.jsx";
import { SlidePreview } from "./SlidePreview.jsx";
import { SpeakerNotes, SpeakerNotesToggle } from "./SpeakerNotes.jsx";
import { SlideZoom } from "./SlideZoom.jsx";
import { slideSize } from "./slideZoom.js";
import { slideHiddenKey } from "./presentationVisibility.js";
import { moveSlide, slideOrder, SLIDE_ORDER_EDIT } from "./presentationOrder.js";
import { availableSlideLayouts, currentSlideLayout, slideLayoutKey, slideLayouts } from "./presentationLayouts.js";
import { draftPresentation, useSlideStructure } from "./useSlideStructure.js";
import { SlideStructureControls } from "./SlideStructureControls.jsx";
import { SlideTransitions } from "./SlideTransitions.jsx";
import { SlideMasterLayout } from "./SlideMasterLayout.jsx";
import { SlideConnectorControl, useSlideConnectors } from "./SlideConnectors.jsx";
import { SlidePictureInput } from "./SlidePictureInput.jsx";
import { SlidePictureFormat } from "./SlidePictureFormat.jsx";
import { pictureLayerKey, pictureLayers, sortCanvasBoxes } from "./presentationLayers.js";
import { canvasTextBoxes } from "./presentationTextBoxes.js";
import { useSlideAnimationEditor } from "./SlideAnimations.jsx";
import { SlideShow, SlideShowCommands } from "./SlideShow.jsx";
import { PresentationViewTabs } from "./PresentationViewTabs.jsx";
import styles from "./presentationViewer.css?inline";
import animationStyles from "./slideShow.css?inline";
import viewStyles from "./presentationViews.css?inline";

const { React, i18n } = globalThis.__taomniHost;
const { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } = React;

export default function PresentationViewer({ document: source, active }) {
  const { locale } = i18n.useLocale();
  const label = (zh, en) => locale === "zh-CN" ? zh : en;
  const [attempt, setAttempt] = useState(0);
  const [load, setLoad] = useState(null);

  const conversion = useRef(null);
  const legacy = source.extension === "ppt" || source.extension === "odp";
  useEffect(() => {
    const task = new AbortController();
    conversion.current = task;
    const update = (state) => {
      if (!task.signal.aborted) setLoad({ source, attempt, ...state });
    };
    async function open() {
      const file = await source.read();
      task.signal.throwIfAborted();
      if (file.size > MAX_PRESENTATION_BYTES) throw new Error("limits");
      const bytes = new Uint8Array(await file.arrayBuffer());
      task.signal.throwIfAborted();
      if (legacy) update({ converting: true });
      const data = legacy ? await convertLegacyPresentation(bytes, source.extension, task.signal) : bytes;
      task.signal.throwIfAborted();
      update({ presentation: openPresentation(data) });
    }
    void open().catch((error) => update({ error }));
    return () => {
      task.abort();
      if (conversion.current === task) conversion.current = null;
    };
  }, [source, attempt, legacy]);

  function cancel() {
    conversion.current?.abort();
    setLoad({ source, attempt, cancelled: true });
  }

  const outcome = load?.source === source && load.attempt === attempt ? load : null;
  return <section className="taoffice-ppt" aria-label={source.name} data-testid="taoffice-ppt">
    <style>{styles}{animationStyles}{viewStyles}</style>
    {outcome?.presentation ? <Presentation source={source} presentation={outcome.presentation} active={active} label={label} legacy={legacy} />
      : outcome?.converting ? <div className="taoffice-ppt-feedback">
        <p role="status">{label("正在转换演示文稿…", "Converting presentation…")}</p>
        <Button data-testid="taoffice-ppt-conversion-cancel" onClick={cancel}>{label("取消转换", "Cancel conversion")}</Button>
      </div> : outcome ? <div className="taoffice-ppt-feedback">
        <p role={outcome.cancelled ? "status" : "alert"} data-testid="taoffice-ppt-error">
          {outcome.cancelled ? label("已取消转换。", "Conversion cancelled.")
            : outcome.error?.message === "limits" ? label("演示文稿超出预览限制。", "This presentation exceeds the preview limits.")
            : outcome.error?.message === "engine" ? label("无法加载转换器，请重试。", "Could not load the presentation converter. Retry the conversion.")
            : legacy ? label("无法转换演示文稿。请确认文件完整且没有密码保护，或在办公软件中另存为 PPTX。",
              "Could not convert the presentation. Check for damage or password protection, or save it as PPTX in your office app.")
            : label("无法打开 PowerPoint 文件。", "Could not open the PowerPoint file.")}
        </p>
        <Button data-testid="taoffice-ppt-retry" onClick={() => setAttempt((value) => value + 1)}>{label("重试", "Retry")}</Button>
      </div> : <p role="status" className="taoffice-ppt-feedback">{label("正在打开演示文稿…", "Opening presentation…")}</p>}
  </section>;
}

function Presentation({ source, presentation: base, active, label, legacy }) {
  const [selectedSlide, setSelectedSlide] = useState(base.slides[0].path);
  const [mode, setMode] = useState("preview");
  const [viewName, setViewName] = useState("normal");
  const [requestedBox, setRequestedBox] = useState(null);
  const [selectedShape, setSelectedShape] = useState(null);
  const [master, setMaster] = useState(null);
  const [show, setShow] = useState(null);
  const [zoom, setZoom] = useState(null);
  const [fitZoom, setFitZoom] = useState(null);
  const [notesOpen, setNotesOpen] = useState(true);
  const editButton = useRef(null);
  const newButton = useRef(null);
  const editField = useRef(null);
  const focusTarget = useRef(null);
  const surface = useRef(null);
  const focusSlide = useRef(false);
  const editHint = useId();
  const saveHint = useId();
  const canvasHint = useId();
  const masterHint = useId();
  const positionId = useId();
  const notesId = useId();
  const viewId = useId();
  const draft = useDocumentDraft(source, (edits) => savePresentationCopy(draftPresentation(base, edits), edits), { concurrentEdits: true });
  const presentation = draftPresentation(base, draft.edits);
  const [transitionPreview, setTransitionPreview] = useState(null);
  const order = draft.edits.get(SLIDE_ORDER_EDIT);
  const slides = useMemo(() => slideOrder(presentation.slides, order), [presentation, order]);
  const slideIds = useMemo(() => slides.map(({ path }) => path), [slides]);
  const hiddenSlides = useMemo(() => slides.map((item) => draft.edits.get(slideHiddenKey(item.path)) ?? item.hidden),
    [slides, draft.edits]);
  const initialOrder = useMemo(() => JSON.stringify(presentation.slides.map(({ path }) => path)), [presentation]);
  const slide = Math.max(0, slides.findIndex(({ path }) => path === selectedSlide));
  const page = slides[slide];
  const note = page.notes;
  const count = slides.length;
  const canSave = Boolean(source.saveCopy);
  const saveOriginal = canSave && !legacy && presentation.editable && !!source.saveOriginal;
  const canRecover = saveOriginal && Boolean(source.openRecovery || source.openDrafts);
  const conflict = saveOriginal && draft.error.startsWith("conflict:");
  const canSaveCopy = draft.dirty || (legacy && !draft.output);
  const canEdit = canSave && presentation.editable && page.paragraphs.length > 0;
  const canvasView = mode === "preview" && viewName === "normal" && !master;
  const structureView = mode === "preview" && viewName !== "notes" && !master;
  const canReorder = canSave && presentation.canReorder && !draft.saving && mode !== "new" && viewName !== "notes" && !master;
  const permitted = canSave && presentation.canReorder;
  const permitCanvasEdits = canSave && presentation.editable;
  const layoutKey = slideLayoutKey(page.path);
  const chosenLayout = draft.edits.get(layoutKey);
  const boxes = useMemo(() => canvasTextBoxes(presentation, page, chosenLayout), [presentation, page, chosenLayout]);
  const picture = selectedShape?.path === page.path ? boxes.find((box) => box.picture && box.id === selectedShape.id) : null;
  const originalLayers = useMemo(() => boxes.some((box) => box.picture) ? pictureLayers(presentation.parts[page.path]) : "",
    [boxes, page, presentation]);
  const layerOrder = draft.edits.get(pictureLayerKey(page.path));
  const canvasBoxes = useMemo(() => sortCanvasBoxes(boxes, layerOrder), [boxes, layerOrder]);
  const layouts = useMemo(() => slideLayouts(presentation), [presentation]);
  const editingMaster = Boolean(master);
  const layoutOptions = useMemo(() => editingMaster ? availableSlideLayouts(presentation.parts, page.path, layouts) : [],
    [editingMaster, presentation, page.path, layouts]);
  const originalLayout = useMemo(() => currentSlideLayout(presentation.parts, page.path), [presentation, page.path]);
  const currentLayout = chosenLayout ?? originalLayout;
  const masterChoice = master?.choice?.path === page.path ? master.choice.layout : currentLayout;
  const structure = useSlideStructure({ draft, edits: draft.edits, presentation, slide: page.path, active, permitted,
    permitCanvasEdits, paused: !structureView || draft.saving, focusSelection(path, focus, shapeId, editText) {
      if (shapeId) setRequestedBox(focus ? { path, id: shapeId, editText, trigger: document.activeElement } : null);
      else focusSlide.current = focus;
      setSelectedSlide(path);
    }, label });
  const pageStatus = label("第 " + (slide + 1) + " 张，共 " + count + " 张", "Slide " + (slide + 1) + " of " + count);

  useLayoutEffect(() => {
    const target = focusTarget.current?.current;
    focusTarget.current = null;
    if (target && !target.disabled) target.focus();
  }, [mode]);
  useLayoutEffect(() => {
    if (!active || !focusSlide.current) return;
    focusSlide.current = false;
    surface.current?.querySelector('[data-testid="taoffice-ppt-thumbnail"][aria-selected="true"]')
      ?.focus({ preventScroll: true });
  }, [active, order, presentation, selectedSlide, viewName]);

  const [settledEdits, setSettledEdits] = useState(draft.edits);
  useEffect(() => {
    if (mode !== "edit") return;
    const timer = setTimeout(() => setSettledEdits(draft.edits), 400);
    return () => clearTimeout(timer);
  }, [mode, draft.edits]);
  const renderEdits = mode === "edit" && draftPresentation(base, settledEdits) === presentation ? settledEdits : draft.edits;
  const previewLayout = editingMaster && masterChoice !== currentLayout ? masterChoice : null;
  const previewLayoutKey = previewLayout ? layoutKey : null;
  const preview = useMemo(() => {
    try {
      const edits = new Map(renderEdits);
      if (order == null) edits.delete(SLIDE_ORDER_EDIT);
      else edits.set(SLIDE_ORDER_EDIT, order);
      if (previewLayoutKey) edits.set(previewLayoutKey, previewLayout);
      return presentationPreviewBytes(presentation, edits);
    } catch {
      return null;
    }
  }, [presentation, renderEdits, order, previewLayoutKey, previewLayout]);

  function select(index) {
    if (slides[index]) setSelectedSlide(slides[index].path);
  }

  function changeView(next, index) {
    if (mode === "new" || !preview) return;
    if (index !== undefined) {
      focusSlide.current = true;
      select(index);
    }
    if (next === viewName) return;
    setMaster(null);
    setMode("preview");
    setRequestedBox(null);
    setSelectedShape(null);
    setTransitionPreview(null);
    setViewName(next);
  }

  function reorder(from, to) {
    if (!canReorder || structure.pending) return;
    const moved = moveSlide(slides, from, to);
    if (moved !== slides) {
      focusSlide.current = true;
      draft.edit(SLIDE_ORDER_EDIT, JSON.stringify(moved.map(({ path }) => path)), initialOrder);
    }
  }

  function save() {
    void draft.save({ allowUnedited: legacy }).catch(() => {});
  }
  const copyLabel = legacy ? label("保存 PPTX 副本…", "Save PPTX copy…") : label("另存副本…", "Save a copy…");

  function returnToPreview(trigger) {
    focusTarget.current = trigger;
    setMode("preview");
  }

  const editReason = !presentation.editable ? label("此演示文稿受保护。", "This presentation is protected.")
    : !page.paragraphs.length ? label("此幻灯片没有可编辑的文本。", "This slide has no editable text.") : "";
  const titles = useMemo(() => slides.map((item) => {
    const first = item.paragraphs[0];
    const edit = first && draft.edits.get(first.id);
    return edit === undefined || !first ? item.visible[0] ?? "" : slideEditText(first, edit);
  }),
    [slides, draft.edits]);
  const slideTitle = titles[slide];
  const description = slideTitle ? pageStatus + " · " + slideTitle : pageStatus;
  const textBoxLabel = label("文本框", "Text box");
  const canvasUnavailable = !canvasView || !permitCanvasEdits || structure.pending || draft.saving;
  const connector = useSlideConnectors({ presentation, path: page.path, boxes, draft, active,
    editable: !canvasUnavailable, label });
  const textCommands = useSlideTextCommands({ page, boxes, draft, active, available: canvasView && permitCanvasEdits,
    busy: structure.pending || draft.saving || Boolean(connector.choosing), platform: source.platform, label });
  const canPlay = active && mode === "preview" && !master && !structure.pending && !connector.choosing && Boolean(preview);
  const canStartShow = canPlay && hiddenSlides.includes(false);
  const canHideSlide = active && permitCanvasEdits && structureView && !structure.pending && !draft.saving && !connector.choosing;
  const hideLabel = label("隐藏幻灯片", "Hide slide");
  function toggleHidden() {
    if (canHideSlide) draft.edit(slideHiddenKey(page.path), !hiddenSlides[slide], page.hidden);
  }
  const animationEditor = useSlideAnimationEditor({ slide: page, draft, boxes, selection: selectedShape,
    available: canvasView, editable: !canvasUnavailable && !connector.choosing, active, label });
  useEffect(() => { if (!active) setShow(null); }, [active]);

  function startShow(current, trigger) {
    if (!canStartShow) return;
    const next = hiddenSlides.indexOf(false, current ? slide : 0);
    const first = next >= 0 ? next : hiddenSlides.indexOf(false);
    setShow({ path: slides[first].path, trigger });
  }
  const canvasReason = !permitCanvasEdits ? label("当前演示文稿为只读。", "This presentation is read-only.")
    : !canvasView ? label("先返回幻灯片画布。", "Return to the slide canvas first.")
      : canvasUnavailable ? label("正在更新演示文稿…", "Updating presentation…") : "";
  const masterAvailable = canSave && mode === "preview" && layouts.length > 0 && Boolean(currentLayout);
  const masterLabel = label("幻灯片母版", "Slide Master");
  const masterReason = masterAvailable ? "" : label("当前幻灯片没有可编辑的已登记版式。",
    "The current slide has no editable registered layout.");
  const saveGuidance = draft.dirty ? label("保存修改后即可新建演示文稿。", "Save your edits to create a new presentation.")
    : legacy ? label("可将转换结果另存为独立 PPTX 文件。", "You can save the conversion as a separate PPTX file.")
      : label("修改幻灯片后即可保存副本。", "Edit the presentation to enable saving a copy.");

  function closeMaster() {
    const trigger = master?.trigger;
    setMaster(null);
    if (!active) return;
    const target = trigger?.getClientRects().length ? trigger
      : surface.current?.querySelector('[data-testid="taoffice-ppt-thumbnail"][aria-selected="true"]');
    target?.focus({ preventScroll: true });
  }

  function openMaster(trigger) {
    if (!masterAvailable) return;
    changeView("normal");
    setMaster({ trigger });
  }

  const masterViewButton = (testId) => <>
    <IconButton className="taoffice-ribbon-icon" data-testid={testId} label={masterLabel}
      disabled={!masterAvailable} aria-pressed={Boolean(master)} aria-describedby={masterReason ? masterHint + testId : undefined}
      onClick={(event) => {
        if (master) closeMaster();
        else openMaster(event.currentTarget);
      }}>
      <LayoutTemplate size={17} aria-hidden="true" />
    </IconButton>
    {masterReason && <span className="taoffice-ppt-structure-status" id={masterHint + testId} role="status">{masterReason}</span>}
  </>;
  const editor = mode === "edit" && <div className="taoffice-ppt-editor" aria-label={label("幻灯片文本", "Slide text")}>
    {page.paragraphs.map((paragraph, index) => <label key={paragraph.id}>
      <span>{label("段落", "Paragraph")} {index + 1}</span>
      <DocumentTextInput ref={index === 0 ? editField : undefined} className="taomni-input" type="text" value={slideEditText(paragraph, draft.edits.get(paragraph.id))}
        data-testid="taoffice-ppt-paragraph" maxLength={MAX_SLIDE_TEXT}
        onEdit={(value) => draft.edit(paragraph.id,
          replaceStyledSlideText(paragraph, draft.edits.get(paragraph.id), value), paragraph.text)} />
    </label>)}
  </div>;
  const notes = <SpeakerNotes id={notesId} open={viewName === "notes" || notesOpen} note={note} label={label}
    page={viewName === "notes"} editable={canSave && presentation.editable && note.editable}
    value={draft.edits.get(note.key) ?? note.text} onEdit={(text) => draft.edit(note.key, text, note.text)} />;

  return <div ref={surface} className="taoffice-ppt-content" onKeyDown={(event) => {
    if (!active || event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (canStartShow && event.key === "F5" && !event.repeat && !event.ctrlKey && !event.metaKey && !event.altKey
      && !event.target.closest('input, textarea, select, [contenteditable="true"]')) {
      event.preventDefault();
      event.stopPropagation();
      startShow(event.shiftKey, document.activeElement);
      return;
    }
    if (connector.choosing && event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      connector.choosing.cancel();
      return;
    }
    const editingNotes = event.target.closest('[data-testid="taoffice-ppt-notes-input"]');
    if (mode !== "new" && canSave && !editingNotes && documentHistoryShortcut(event, source.platform, draft)) return;
    if (mode === "edit" && event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      returnToPreview(editButton);
      return;
    }
    const modifier = source.platform === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (mode !== "new" && modifier && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "s" && canSave && canSaveCopy) {
      event.preventDefault();
      event.stopPropagation();
      save();
    }
  }}>
    <DocumentRibbon name={source.name} platform={source.platform} label={label}
      draft={draft} canSave={canSave && canSaveCopy && mode !== "new"} onSave={save}
      saveLabel={saveOriginal ? label("保存", "Save") : copyLabel}
      saveTestId={saveOriginal ? "taoffice-document-save" : "taoffice-ppt-save"} testId="taoffice-ppt-ribbon"
      copy={saveOriginal && <Button data-testid="taoffice-ppt-save" disabled={!draft.dirty || draft.saving || mode === "new"}
        aria-describedby={!draft.dirty && mode !== "new" ? saveHint : undefined}
        onClick={() => void draft.save({ copy: true }).catch(() => {})}>{copyLabel}</Button>}
      menuGroups={[{ label: label("幻灯片放映", "Slide Show"), children: [
        { label: label("从头开始", "From beginning"), disabled: !canStartShow, onClick: () => startShow(false, null) },
        { label: label("从当前页开始", "From current slide"), disabled: !canStartShow, onClick: () => startShow(true, null) },
        { label: hideLabel, checked: hiddenSlides[slide], disabled: !canHideSlide, onClick: toggleHidden },
      ] }]}
      groupsByTab={[
        { id: "home", label: label("开始", "Home"), groups: [{
          label: label("幻灯片", "Slides"),
          content: <>
            <Button ref={newButton} data-testid="taoffice-ppt-new" aria-pressed={mode === "new"}
              disabled={!canSave || draft.dirty || draft.saving || mode === "new" || Boolean(master)} aria-describedby={draft.dirty ? saveHint : undefined}
              data-taomni-tooltip={draft.dirty ? saveGuidance : undefined}
              onClick={() => setMode("new")}>{label("新建演示文稿…", "New presentation…")}</Button>
            <Button ref={editButton} data-testid="taoffice-ppt-edit" aria-pressed={mode === "edit"}
              aria-describedby={editReason ? editHint : undefined}
              disabled={viewName !== "normal" || mode === "new" || Boolean(master) || (!canEdit && mode !== "edit")}
              onClick={() => {
                if (mode === "edit") returnToPreview(editButton);
                else {
                  focusTarget.current = editField;
                  setMode("edit");
                }
              }}>{label("文本大纲", "Text outline")}</Button>
            {permitted && structureView && <SlideStructureControls active={active} slide={page.path} count={count}
              layouts={layouts} busy={structure.pending || draft.saving} limit={MAX_SLIDES}
              change={structure.change} label={label} platform={source.platform} />}
            {canSave && presentation.canReorder && <>
              <Button data-testid="taoffice-ppt-move-slide-up" disabled={!canReorder || structure.pending || slide === 0}
                onClick={() => reorder(slide, slide - 1)}>{label("上移幻灯片", "Move slide up")}</Button>
              <Button data-testid="taoffice-ppt-move-slide-down" disabled={!canReorder || structure.pending || slide === count - 1}
                onClick={() => reorder(slide, slide + 1)}>{label("下移幻灯片", "Move slide down")}</Button>
            </>}
          </>,
        }, { label: label("字体", "Font"), content: textCommands.fontButtons },
        { label: label("段落", "Paragraph"), content: textCommands.paragraphButtons }, ...(canRecover ? [{
          label: label("恢复", "Recovery"),
          content: <>
            {source.openRecovery && <Button data-testid="taoffice-document-open-backups" disabled={draft.saving}
              onClick={source.openRecovery}>{label("恢复上一版本…", "Restore previous version…")}</Button>}
            {source.openDrafts && <Button data-testid="taoffice-document-open-drafts" disabled={draft.saving}
              onClick={source.openDrafts}>{label("恢复草稿…", "Recover draft…")}</Button>}
          </>,
        }] : [])] },
        { id: "insert", label: label("插入", "Insert"), groups: [{
          label: label("文本", "Text"),
          content: <>
            <IconButton className="taoffice-ribbon-icon" data-testid="taoffice-ppt-insert-textbox" label={textBoxLabel}
              disabled={!permitCanvasEdits || !canvasView} aria-disabled={canvasUnavailable || undefined}
              aria-describedby={canvasReason ? canvasHint : undefined} onClick={() => {
                if (!canvasUnavailable) void structure.change("textBox", textBoxLabel);
              }}>
              <TextCursorInput size={17} aria-hidden="true" />
            </IconButton>
            {canvasReason && <span role="status" id={canvasHint} className="taoffice-ppt-structure-status">{canvasReason}</span>}
          </>,
        }, {
          label: label("图像", "Images"),
          content: <SlidePictureInput slide={page.path} revision={draft.revision} active={active}
            disabled={!permitCanvasEdits || !canvasView} busy={canvasUnavailable}
            descriptionId={canvasReason ? canvasHint : undefined} change={structure.change}
            choosePicture={source.choosePicture} label={label} />,
        }, {
          label: label("插图", "Illustrations"),
          content: <>
            <IconButton className="taoffice-ribbon-icon" data-testid="taoffice-ppt-insert-rectangle"
              label={label("插入矩形", "Insert rectangle")} disabled={!permitCanvasEdits || !canvasView}
              aria-disabled={canvasUnavailable || undefined} aria-describedby={canvasReason ? canvasHint : undefined}
              onClick={() => {
                if (!canvasUnavailable) void structure.change("shape", label("矩形", "Rectangle"));
              }}>
              <Square size={17} aria-hidden="true" />
            </IconButton>
            <SlideConnectorControl control={connector.control} label={label} />
          </>,
        }] },
        { id: "design", label: label("设计", "Design"), groups: [{
          label: label("母版", "Master"),
          content: masterViewButton("taoffice-ppt-master-open"),
        }] },
        { id: "transition", label: label("切换", "Transitions"), groups: [{
          label: label("切换到此幻灯片", "Transition to this slide"),
          content: <SlideTransitions slide={page} draft={draft} editable={!canvasUnavailable}
            canPreview={canvasView && active} label={label}
            onPreview={(effect) => setTransitionPreview({ path: page.path, effect })} />,
        }] },
        { id: "animation", label: label("动画", "Animations"), groups: [{
          label: label("动画", "Animations"),
          content: animationEditor.controls((entry, trigger) => {
            if (canPlay && entry) setShow({ path: page.path, preview: entry, trigger });
          }),
        }] },
        { id: "show", label: label("幻灯片放映", "Slide Show"), groups: [{
          label: label("开始放映", "Start slide show"),
          content: <SlideShowCommands canStart={canStartShow} platform={source.platform} onStart={startShow} label={label} />,
        }, {
          label: label("设置", "Set up"),
          content: <Button data-testid="taoffice-ppt-hide-slide" aria-pressed={hiddenSlides[slide]} disabled={!canHideSlide}
            onClick={toggleHidden}>{hideLabel}</Button>,
        }] },
        ...(picture && permitCanvasEdits && canvasView ? [{
          id: "picture", label: label("图片格式", "Picture Format"), groups: [{
            label: label("排列", "Arrange"),
            content: <SlidePictureFormat key={page.path + ":" + picture.id} path={page.path} picture={picture}
              boxes={boxes} layers={originalLayers} draft={draft} dimensions={presentation}
              active={active} busy={canvasUnavailable || Boolean(connector.choosing)} label={label} />,
          }],
        }] : []),
        { id: "view", label: label("视图", "View"), groups: [{
          label: label("演示文稿视图", "Presentation Views"),
          content: <PresentationViewTabs id={viewId} selected={viewName} change={changeView} label={label}
            disabled={mode === "new" || !preview} />,
        }, {
          label: masterLabel,
          content: masterViewButton("taoffice-ppt-view-master"),
        }] },
      ]} />
    {legacy && mode !== "new" && <p className="taoffice-ppt-feedback" data-testid="taoffice-ppt-conversion">
      {label("已导入为 PPTX。请检查复杂版式、动画和嵌入对象。", "Imported as PPTX. Review complex layouts, animations and embedded objects.")}
    </p>}
    {canSave && mode !== "new" && editReason && <p id={editHint} className="taoffice-ppt-feedback">{editReason}</p>}
    {structure.error && <p className="taoffice-ppt-feedback" role="alert">{structure.error}</p>}
    {conflict && <DocumentSaveConflict label={label} source={source} draft={draft} />}
    {draft.draftError && <p className="taoffice-ppt-feedback" role="status">
      {label("当前草稿尚未落盘。", "The current draft has not been stored.")} {draft.draftError}
    </p>}
    {draft.error && !conflict && <p className="taoffice-ppt-feedback" role="alert">{draft.error}</p>}
    {mode === "new" ? <NewPresentation source={source} active={active} label={label}
      restoreFocus={() => returnToPreview(newButton)} /> : preview ? <>
      <SlidePreview bytes={preview} slide={slide} width={presentation.width} height={presentation.height} description={description}
        label={label} titles={titles} slideIds={slideIds} active={active} select={select} platform={source.platform}
        view={{ size: slideSize(presentation.widthEmu, presentation.heightEmu), zoom, onFitChange: setFitZoom }}
        workspace={{ id: viewId, selected: viewName, hiddenSlides, sorter: { open: (index) => changeView("normal", index) } }}
        notes={notes}
        canvas={permitCanvasEdits ? { boxes: canvasBoxes, draft, dimensions: presentation, textCommands, busy: structure.pending || draft.saving,
          connector: connector.choosing, connections: connector.connections,
          actions: {
            editable: !canvasUnavailable && !connector.choosing,
            originalLayers,
            canAnimate: canvasView,
            openAnimation: animationEditor.openFor,
            canLayout: masterAvailable && !structure.pending && !draft.saving,
            openLayout: openMaster,
            canInsert: !canvasUnavailable && !connector.choosing,
            insertTextBox: () => void structure.change("textBox", textBoxLabel),
            insertRectangle: () => void structure.change("shape", label("矩形", "Rectangle")),
            canNewSlide: permitted && structureView && !structure.pending && !draft.saving && count < MAX_SLIDES
              && Boolean(layouts.find(({ id }) => id === currentLayout)?.id ?? layouts[0]?.id),
            newSlide: () => void structure.change("insert", layouts.find(({ id }) => id === currentLayout)?.id ?? layouts[0]?.id),
            canHide: canHideSlide,
            hidden: hiddenSlides[slide],
            toggleHidden,
            canShow: canStartShow,
            startShow: (trigger) => startShow(true, trigger),
          },
          onSelect: (id) => setSelectedShape((previous) => previous?.id === id && previous.path === page.path
            ? previous : { path: page.path, id }),
          requested: requestedBox?.path === page.path ? requestedBox : null } : undefined}
        sidePanel={animationEditor.panel}
        transition={active && canvasView && transitionPreview?.path === page.path ? transitionPreview : null}
        thumbnailActions={{ layout: layouts.find(({ id }) => id === currentLayout)?.id ?? layouts[0]?.id,
          toggleHidden: canHideSlide ? toggleHidden : undefined, hidden: hiddenSlides[slide],
          openLayout: masterAvailable ? openMaster : undefined,
          limit: MAX_SLIDES, busy: structure.pending || draft.saving || !!connector.choosing }}
        changeStructure={permitted && structureView ? structure.change : undefined}
        reorder={canReorder && !structure.pending ? reorder : undefined}>
        {master ? (content) => <SlideMasterLayout layouts={layoutOptions} current={currentLayout ?? ""} choice={masterChoice ?? ""}
          enabled={!draft.saving && !structure.pending && masterAvailable} active={active} label={label}
          onChoose={(layout) => setMaster({ ...master, choice: { path: page.path, layout } })}
          onClose={closeMaster} onApply={(layout) => {
            draft.edit(layoutKey, layout, originalLayout);
            closeMaster();
          }}>{content}</SlideMasterLayout> : editor}
      </SlidePreview>
      <footer className="taoffice-ppt-statusbar">
        <div className="taoffice-ppt-page-navigation">
          <span id={positionId} aria-live="polite" data-testid="taoffice-ppt-position" className="taoffice-ppt-position">{pageStatus}</span>
          <IconButton className="taomni-btn taoffice-ppt-zoom-button" data-variant="ghost" data-testid="taoffice-ppt-prev"
            disabled={slide === 0} aria-describedby={positionId}
            label={label("上一张幻灯片", "Previous slide")} onClick={() => select(slide - 1)}>
            <ChevronLeft size={14} aria-hidden="true" />
          </IconButton>
          <IconButton className="taomni-btn taoffice-ppt-zoom-button" data-variant="ghost" data-testid="taoffice-ppt-next"
            disabled={slide === count - 1} aria-describedby={positionId}
            label={label("下一张幻灯片", "Next slide")} onClick={() => select(slide + 1)}>
            <ChevronRight size={14} aria-hidden="true" />
          </IconButton>
        </div>
        {canSave && <div className="taoffice-ppt-status-message">
          <span id={saveHint} className="taoffice-ppt-status-text" data-testid="taoffice-ppt-save-hint"
            hidden={Boolean(draft.output)} tabIndex={draft.output ? undefined : 0} data-taomni-tooltip={saveGuidance}>
            {saveGuidance}
          </span>
          {draft.output && <span className="taoffice-ppt-status-text" role="status" data-testid="taoffice-ppt-output"
            tabIndex={0} data-taomni-tooltip={draft.output}>{draft.output}</span>}
        </div>}
        <div className="taoffice-ppt-view-tools">
          {viewName === "normal" && <SpeakerNotesToggle id={notesId} open={notesOpen} onToggle={(event) => {
            event.currentTarget.focus({ preventScroll: true });
            setNotesOpen((current) => !current);
          }} label={label} />}
          <PresentationViewTabs id={viewId} selected={viewName} change={changeView} label={label} compact />
          {canvasView && <SlideZoom zoom={zoom ?? fitZoom ?? 100} fitted={zoom == null}
            onChange={setZoom} label={label} />}
        </div>
      </footer>
    </> : editor || <p className="taoffice-ppt-feedback" role="alert">{label("无法准备演示文稿预览。", "Could not prepare the presentation preview.")}</p>}
    {show && active && <SlideShow opening={show} presentation={presentation} slides={slides} hiddenSlides={hiddenSlides} titles={titles}
      edits={draft.edits} close={() => setShow(null)} label={label} />}
  </div>;
}
