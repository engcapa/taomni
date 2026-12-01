import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal.tsx";
import { alignPicture, movePictureLayer, pictureLayerKey } from "./presentationLayers.js";
import { editShapeFrame, shapeFrameKey } from "./presentationTransforms.js";

const { React } = globalThis.__taomniHost;
const choices = [
  ["left", "靠左", "Left"], ["center", "水平居中", "Center"], ["right", "靠右", "Right"],
  ["top", "靠上", "Top"], ["middle", "垂直居中", "Middle"], ["bottom", "靠下", "Bottom"],
];

export function SlidePictureFormat({ path, picture, boxes, layers, draft, dimensions, active, busy, label }) {
  const [request, setRequest] = React.useState(null);
  const controlsId = React.useId();
  const alternatives = boxes.filter(({ id }) => id !== picture.id);
  const allowed = active && !busy;
  const key = pictureLayerKey(path);
  const order = draft.edits.get(key) ?? layers;
  const forward = movePictureLayer(order, picture.id, 1);
  const backward = movePictureLayer(order, picture.id, -1);
  const alignEnabled = allowed && picture.move && alternatives.length > 0;
  const hasLayerAction = forward !== order || backward !== order;
  const close = () => setRequest(null);
  return <div className="taoffice-ppt-picture-format">
    <Button data-testid="taoffice-ppt-picture-align" disabled={!alignEnabled}
      aria-describedby={!alignEnabled ? controlsId : undefined}
      onClick={(event) => setRequest({ origin: event.currentTarget, revision: draft.revision })}>
      {label("对齐到形状…", "Align to Shape…")}
    </Button>
    <Button data-testid="taoffice-ppt-picture-forward" disabled={!allowed || forward === order}
      aria-describedby={forward === order ? controlsId : undefined} onClick={() => draft.edit(key, forward, layers)}>
      {label("上移一层", "Bring Forward")}
    </Button>
    <Button data-testid="taoffice-ppt-picture-backward" disabled={!allowed || backward === order}
      aria-describedby={backward === order ? controlsId : undefined} onClick={() => draft.edit(key, backward, layers)}>
      {label("下移一层", "Send Backward")}
    </Button>
    <span id={controlsId} className="taoffice-ppt-structure-status">
      {!picture.move || !alternatives.length ? label("没有可用的对齐对象。", "There is no shape to align to.")
        : !hasLayerAction ? label("没有相邻对象可调整层次。", "There is no adjacent object to reorder.")
          : forward === order ? label("图片位于最上层。", "The picture is in front.")
            : backward === order ? label("图片位于最下层。", "The picture is at the back.") : ""}
    </span>
    {request && active && <AlignPicker alternatives={alternatives} request={request} label={label} close={close}
      apply={(target, side) => {
        if (!allowed || request.revision !== draft.revision) {
          return label("幻灯片已更改。请重新打开对齐操作。", "The slide changed. Open the alignment dialog again.");
        }
        const shape = alternatives.find(({ id }) => id === target);
        const current = (box) => draft.edits.get(shapeFrameKey(path, box.id)) ?? box.frame;
        const result = shape && alignPicture(current(picture), current(shape), side, dimensions);
        if (!result) return label("图片无法在页面内按此方式对齐。请选择其它边缘。",
          "The picture would extend past the slide. Select a different alignment.");
        editShapeFrame(draft, path, picture, result);
        close();
        return "";
      }} />}
  </div>;
}

function AlignPicker({ alternatives, request, label, close, apply }) {
  const id = React.useId();
  const [target, setTarget] = React.useState(alternatives[0]?.id ?? "");
  const [side, setSide] = React.useState("left");
  const [error, setError] = React.useState("");
  return <Modal title={label("对齐到形状", "Align to Shape")} testId="taoffice-ppt-picture-align-dialog"
    initialFocus='[data-testid="taoffice-ppt-picture-align-target"]:checked'
    returnFocus={request.origin} onCancel={close} footer={<>
      <Button data-testid="taoffice-ppt-picture-align-cancel" onClick={close}>{label("取消", "Cancel")}</Button>
      <Button variant="primary" data-testid="taoffice-ppt-picture-align-apply" disabled={!target}
        onClick={() => setError(apply(target, side))}>{label("应用", "Apply")}</Button>
    </>}>
    <fieldset className="taoffice-ppt-align-targets">
      <legend>{label("参照形状", "Reference shape")}</legend>
      {alternatives.map((box) => <label key={box.id}>
        <input type="radio" name={id + "-shape"} value={box.id} checked={target === box.id}
          data-testid={target === box.id ? "taoffice-ppt-picture-align-target" : undefined}
          onChange={() => { setTarget(box.id); setError(""); }} />
        {box.name || box.paragraphs[0]?.text || label("形状 ", "Shape ") + box.id}
      </label>)}
    </fieldset>
    <label htmlFor={id + "-side"}>{label("对齐方式", "Alignment")}</label>
    <select id={id + "-side"} value={side} className="taomni-input"
      data-testid="taoffice-ppt-picture-align-side" onChange={(event) => { setSide(event.target.value); setError(""); }}>
      {choices.map(([value, zh, en]) => <option key={value} value={value}>{label(zh, en)}</option>)}
    </select>
    {error && <p role="alert">{error}</p>}
  </Modal>;
}
