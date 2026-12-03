import { movePictureLayer, movePictureLayerEdge, pictureLayerKey } from "./presentationLayers.js";
import { slideEditText } from "./slideTextFormat.js";

const { React } = globalThis.__taomniHost;
const { useId, useState } = React;

export function slideCanvasMenuAvailable() {
  return Boolean(globalThis.__taomniHost.ui?.AnchoredMenu);
}

// Context menu for PPT canvas pictures, text boxes/shapes, and slide background.
export function SlideCanvasMenu({ request, close, actions, path, draft, busy, label, platform }) {
  const Menu = globalThis.__taomniHost.ui?.AnchoredMenu;
  const [point, setPoint] = useState(null);
  const id = useId();
  if (!Menu || !request) return null;

  const trigger = request.trigger;
  const mod = platform === "macos" ? "⌘" : "Ctrl+";
  const restore = () => {
    if (trigger?.isConnected) trigger.focus({ preventScroll: true });
  };

  let items;
  let ariaLabel;
  if (request.kind === "picture" && request.box) {
    const box = request.box;
    const key = pictureLayerKey(path);
    const baseLayers = actions?.originalLayers ?? "";
    const order = draft.edits.get(key) ?? baseLayers;
    const forward = movePictureLayer(order, box.id, 1);
    const backward = movePictureLayer(order, box.id, -1);
    const front = movePictureLayerEdge(order, box.id, "front");
    const back = movePictureLayerEdge(order, box.id, "back");
    const editable = !busy && Boolean(actions?.editable);
    ariaLabel = label("图片操作", "Picture actions");
    items = [
      {
        label: label("上移一层", "Bring Forward"),
        testId: "taoffice-ppt-context-bring-forward",
        disabled: !editable || forward === order,
        onClick: () => { draft.edit(key, forward, baseLayers); restore(); },
      },
      {
        label: label("下移一层", "Send Backward"),
        testId: "taoffice-ppt-context-send-backward",
        disabled: !editable || backward === order,
        onClick: () => { draft.edit(key, backward, baseLayers); restore(); },
      },
      {
        label: label("置于顶层", "Bring to Front"),
        testId: "taoffice-ppt-context-bring-front",
        disabled: !editable || front === order,
        onClick: () => { draft.edit(key, front, baseLayers); restore(); },
      },
      {
        label: label("置于底层", "Send to Back"),
        testId: "taoffice-ppt-context-send-back",
        disabled: !editable || back === order,
        onClick: () => { draft.edit(key, back, baseLayers); restore(); },
      },
      { label: "", separator: true },
      {
        label: label("动画窗格…", "Animation Pane…"),
        testId: "taoffice-ppt-context-animate",
        disabled: !actions?.canAnimate,
        onClick: () => actions?.openAnimation?.(box.id, trigger),
      },
    ];
  } else if (request.kind === "object" && request.box) {
    const box = request.box;
    const text = box.paragraphs.map((paragraph) => slideEditText(paragraph, draft.edits.get(paragraph.id))).join("\n").trim();
    ariaLabel = box.paragraphs.length ? label("文本框操作", "Text box actions") : label("形状操作", "Shape actions");
    items = [
      {
        label: label("编辑文本", "Edit text"),
        shortcut: "Enter",
        testId: "taoffice-ppt-context-edit-text",
        disabled: busy || !box.paragraphs.length,
        onClick: () => request.startEdit?.(box),
      },
      {
        label: label("复制文本", "Copy text"),
        shortcut: mod + "C",
        testId: "taoffice-ppt-context-copy-text",
        disabled: !text,
        onClick: () => {
          const writer = globalThis.navigator?.clipboard?.writeText;
          if (typeof writer === "function") void Promise.resolve(writer.call(globalThis.navigator.clipboard, text)).catch(() => {});
          restore();
        },
      },
      { label: "", separator: true },
      {
        label: label("动画窗格…", "Animation Pane…"),
        testId: "taoffice-ppt-context-animate",
        disabled: !actions?.canAnimate,
        onClick: () => actions?.openAnimation?.(box.id, trigger),
      },
    ];
  } else {
    ariaLabel = label("幻灯片操作", "Slide actions");
    items = [
      {
        label: label("版式…", "Layout…"),
        testId: "taoffice-ppt-context-slide-layout",
        disabled: !actions?.canLayout,
        onClick: () => actions?.openLayout?.(trigger),
      },
      {
        label: label("插入文本框", "Insert text box"),
        testId: "taoffice-ppt-context-insert-textbox",
        disabled: !actions?.canInsert,
        onClick: () => { restore(); actions?.insertTextBox?.(); },
      },
      {
        label: label("插入矩形", "Insert rectangle"),
        testId: "taoffice-ppt-context-insert-rectangle",
        disabled: !actions?.canInsert,
        onClick: () => { restore(); actions?.insertRectangle?.(); },
      },
      { label: "", separator: true },
      {
        label: label("新建幻灯片", "New slide"),
        testId: "taoffice-ppt-context-slide-new",
        disabled: !actions?.canNewSlide,
        onClick: () => { restore(); actions?.newSlide?.(); },
      },
      {
        label: label("隐藏幻灯片", "Hide slide"),
        checked: Boolean(actions?.hidden),
        testId: "taoffice-ppt-context-slide-hide",
        disabled: !actions?.canHide,
        onClick: () => { actions?.toggleHidden?.(); restore(); },
      },
      { label: "", separator: true },
      {
        label: label("从当前幻灯片放映", "Play from current slide"),
        shortcut: "Shift+F5",
        testId: "taoffice-ppt-context-slide-show",
        disabled: !actions?.canShow,
        onClick: () => actions?.startShow?.(trigger),
      },
    ];
  }

  return <>
    {request.point && <span ref={setPoint} aria-hidden="true" style={{
      position: "fixed", left: request.point.x, top: request.point.y, width: 0, height: 0, pointerEvents: "none",
    }} />}
    {(!request.point || point) && <Menu id={id} anchor={{ current: point ?? trigger }}
      ariaLabel={ariaLabel} testId="taoffice-ppt-canvas-menu" items={items}
      onClose={(reason) => {
        close();
        if (reason === "escape") restore();
      }} />}
  </>;
}
