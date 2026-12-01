import { useId, useRef, useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";

const fields = [
  ["x", ["横向起点", "Left"], 0], ["y", ["纵向起点", "Top"], 0],
  ["width", ["宽度", "Width"], 1], ["height", ["高度", "Height"], 1],
];

export function RasterOperationDialog({ kind, origin, image, label, busy, onApply, onClose }) {
  const id = useId();
  const form = useRef(null);
  const [region, setRegion] = useState({ x: "0", y: "0", width: String(image.width), height: String(image.height) });
  const [color, setColor] = useState("#e53e3e");
  const [invalid, setInvalid] = useState("");
  const [failure, setFailure] = useState(false);
  const mark = kind === "mark";
  const composing = useRef(false);
  const limits = () => ({
    x: image.width - 1, y: image.height - 1,
    width: image.width - Number(region.x), height: image.height - Number(region.y),
  });

  async function submit(event) {
    event.preventDefault();
    if (busy || composing.current) return;
    const bounds = limits();
    const bad = fields.find(([name, , minimum]) => {
      const value = Number(region[name]);
      return !/^\d+$/.test(region[name]) || !Number.isSafeInteger(value) || value < minimum || value > bounds[name];
    });
    if (bad) {
      setInvalid(bad[0]);
      form.current.elements.namedItem(bad[0])?.focus();
      return;
    }
    setInvalid("");
    setFailure(false);
    const area = Object.fromEntries(fields.map(([name]) => [name, Number(region[name])]));
    const action = mark
      ? { kind, region: area, color: [1, 3, 5].map((index) => parseInt(color.slice(index, index + 2), 16)) }
      : { kind, region: area };
    if (await onApply(action)) onClose();
    else setFailure(true);
  }

  return <Modal title={mark ? label("矩形标注", "Rectangle annotation") : label("按像素裁剪", "Crop in pixels")}
    testId="taoffice-image-region-dialog" initialFocus='[data-testid="taoffice-image-region-x"]'
    returnFocus={origin} onCancel={() => { if (!busy) onClose(); }}
    footer={<>
      <Button data-testid="taoffice-image-region-cancel" disabled={busy} onClick={onClose}>{label("取消", "Cancel")}</Button>
      <Button type="submit" form={id} variant="primary" busy={busy}
        data-testid="taoffice-image-region-confirm">{label("应用", "Apply")}</Button>
    </>}>
    <form ref={form} id={id} onSubmit={(event) => { void submit(event); }} noValidate
      onCompositionStart={() => { composing.current = true; }}
      onCompositionEnd={() => { composing.current = false; }}>
      <p>{label("坐标从当前图像左上角起算，单位为像素。", "Coordinates start at the current image’s upper-left corner, in pixels.")}</p>
      {busy && <p role="status">{label("正在应用像素修改…", "Applying pixel edits…")}</p>}
      {invalid && <p id={id + "-error"} role="alert" data-testid="taoffice-image-region-error">
        {label("请输入图像范围内的整数坐标和尺寸。", "Enter whole-number coordinates and dimensions inside the image.")}
      </p>}
      {failure && <p role="alert">{label("无法渲染该区域，请调整范围后重试。", "Could not render this region. Adjust it and try again.")}</p>}
      <fieldset className="taoffice-image-region" disabled={busy}>
        {fields.map(([name, labels, minimum]) => <label key={name}>{label(...labels)}
          <input type="number" className="taomni-input" name={name}
            data-testid={"taoffice-image-region-" + name} min={minimum}
            max={Math.max(minimum, limits()[name] || minimum)} step={1} required
            aria-invalid={name === invalid || undefined} aria-describedby={name === invalid ? id + "-error" : undefined}
            value={region[name]} onChange={(event) => setRegion({ ...region, [name]: event.target.value })} />
        </label>)}
        {mark && <label>{label("描边颜色", "Stroke color")}
          <input type="color" className="taomni-input" data-testid="taoffice-image-mark-color"
            value={color} onChange={(event) => setColor(event.target.value)} />
        </label>}
      </fieldset>
    </form>
  </Modal>;
}
