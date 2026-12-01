import DOMPurify from "dompurify";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import { encodeDrawio } from "./drawioFormat.js";
import { exportDrawioVsdx } from "./drawioVsdx.js";

const { useEffect, useId, useRef, useState } = globalThis.__taomniHost.React;

export function DrawioSaveAs({ request, source, label, snapshot, readSvg, onClose, onSaved }) {
  const choices = [
    ["drawio", label("draw.io 图纸 (*.drawio)", "draw.io diagram (*.drawio)")],
    ["vsdx", label("Microsoft Visio 图纸 (*.vsdx)", "Microsoft Visio drawing (*.vsdx)")],
    ["svg", label("SVG 图像，仅当前页 (*.svg)", "SVG image, current page (*.svg)")],
  ];
  const [format, setFormat] = useState(request.exporting ? "svg" : "drawio");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const form = useId();
  const running = useRef(false);
  const active = useRef(true);
  const confirm = useRef(null);
  useEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);

  async function submit(event) {
    event.preventDefault();
    if (running.current) return;
    running.current = true;
    setBusy(true);
    setError("");
    try {
      const xml = await snapshot();
      let bytes;
      let adjustment;
      if (format === "drawio") {
        bytes = encodeDrawio(xml);
      } else if (format === "vsdx") {
        const converted = exportDrawioVsdx(xml);
        bytes = converted.bytes;
        if (converted.adjustments.length) adjustment = label(
          "VSDX 中简化了部分图形、连线路由或效果。", "The VSDX simplifies some shapes, routes or effects.");
      } else {
        const svg = DOMPurify.sanitize(await readSvg(), {
          USE_PROFILES: { svg: true, svgFilters: true },
          FORBID_TAGS: ["style", "a", "animate", "animateMotion", "animateTransform", "set"],
        });
        bytes = new TextEncoder().encode(svg);
      }
      if (!active.current) return;
      const path = await source.saveCopy(bytes, { extension: format });
      if (path && active.current) onSaved(path, adjustment);
    } catch (failure) {
      if (active.current) setError(failure.message ?? String(failure));
    } finally {
      running.current = false;
      if (active.current) {
        setBusy(false);
        requestAnimationFrame(() => {
          const button = confirm.current;
          if (button && button.ownerDocument.activeElement === button.closest("dialog")) button.focus();
        });
      }
    }
  }

  return <Modal title={label("另存图纸", "Save diagram as")} testId="taoffice-drawio-save-dialog"
    initialFocus='[data-testid="taoffice-drawio-save-format"]' returnFocus={request.origin}
    onCancel={() => { if (!running.current) onClose(); }}
    footer={<>
      <Button data-testid="taoffice-drawio-save-cancel" disabled={busy} onClick={onClose}>{label("取消", "Cancel")}</Button>
      <Button data-testid="taoffice-drawio-save-confirm" ref={confirm} variant="primary" type="submit" form={form} busy={busy}>
        {busy ? label("正在保存…", "Saving…") : label("保存", "Save")}
      </Button>
    </>}>
    <form id={form} onSubmit={(event) => void submit(event)} className="taoffice-drawio-copy-form">
      <label htmlFor={form + "-format"}>{label("文件格式", "File format")}</label>
      <select id={form + "-format"} className="taomni-input" data-testid="taoffice-drawio-save-format"
        value={format} disabled={busy} onChange={(event) => setFormat(event.target.value)}>
        {choices.map(([value, name]) => <option key={value} value={value}>{name}</option>)}
      </select>
      {format === "vsdx" && <p>{label("导出可编辑的 Visio 文件。复杂形状和样式可能简化。",
        "Exports an editable Visio drawing. Complex shapes and styles may be simplified.")}</p>}
      {error && <p role="alert">{error}</p>}
    </form>
  </Modal>;
}
