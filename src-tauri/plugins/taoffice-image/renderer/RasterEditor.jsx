import { WorkspaceFileSlot } from "../../../crates/taomni-plugin-api/frontend/ui/WorkspaceFileSlot.js";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { RasterOperationDialog } from "./RasterOperationDialog.jsx";
import { useRasterEditing } from "./useRasterEditing.js";

function usePreviewUrl(image) {
  const [preview, setPreview] = useState(null);
  useEffect(() => {
    if (!image) return;
    const url = URL.createObjectURL(new Blob([image.bytes], { type: "image/png" }));
    setPreview({ image, url });
    return () => URL.revokeObjectURL(url);
  }, [image]);
  return preview?.image === image ? preview?.url : undefined;
}

export default function RasterEditor({ source, active, label }) {
  const editing = useRasterEditing(source);
  const [dialog, setDialog] = useState(null);
  const saveOrigin = useRef(null);
  const preview = usePreviewUrl(editing.image);
  const { image, busy, canEdit } = editing;
  const readOnly = !source.saveCopy;
  const controlsDisabled = !image || busy;
  const errors = {
    format: label("此文件并非可读的 PNG 或 JPEG。", "The file is not a readable PNG or JPEG."),
    limits: label("图像或输出超过 32 MiB 或像素尺寸限制。", "The image or output exceeds its 32 MiB or pixel size limits."),
    coordinates: label("标注或裁剪范围超出图像。", "The crop or annotation is outside the image."),
    encode: label("无法编码图像副本。请尝试其它格式。", "Could not encode the image copy. Try another format."),
    engine: label("图像处理未完成，请重试。", "Image processing could not finish. Try again."),
    timeout: label("图像处理超时，请重试。", "Image processing timed out. Try again."),
  };

  useEffect(() => {
    if (!active) setDialog(null);
  }, [active]);

  useLayoutEffect(() => {
    if (busy) return;
    const origin = saveOrigin.current;
    saveOrigin.current = null;
    if (active && origin?.isConnected && document.activeElement === document.body) {
      origin.focus({ preventScroll: true });
    }
  }, [active, busy]);

  function edit(kind) {
    void editing.edit({ kind });
  }

  function save(origin) {
    if (controlsDisabled || saveOrigin.current) return;
    saveOrigin.current = origin;
    void editing.save();
  }

  function keyDown(event) {
    if (event.nativeEvent.isComposing || event.keyCode === 229 || event.altKey || !active) return;
    const mac = source.platform === "macos";
    const mod = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (mod && event.key.toLowerCase() === "s" && !event.shiftKey && !readOnly) {
      event.preventDefault();
      event.stopPropagation();
      save(document.activeElement);
    }
  }

  return <section className="taoffice-image taoffice-raster-editor" data-testid="taoffice-raster-editor"
    data-dirty={editing.dirty} aria-label={source.name} aria-busy={busy} onKeyDown={keyDown}>
    <div className="taoffice-image-tools">
      <WorkspaceFileSlot groups={[{ label: label("图像", "Image"), children: [
        { label: label("向左旋转", "Rotate left"), disabled: readOnly || controlsDisabled || !canEdit, onClick: () => edit("rotate-left") },
        { label: label("向右旋转", "Rotate right"), disabled: readOnly || controlsDisabled || !canEdit, onClick: () => edit("rotate-right") },
        { label: label("撤销", "Undo"), disabled: readOnly || controlsDisabled || !editing.canUndo, onClick: () => void editing.undo() },
        { label: label("重做", "Redo"), disabled: readOnly || controlsDisabled || !editing.canRedo, onClick: () => void editing.redo() },
      ] }]} />
      <span>{readOnly ? label("只读图片", "Read-only image") : label("原图编辑", "Edit original pixels")}</span>
      {image && <span data-testid="taoffice-raster-size" data-width={image.width} data-height={image.height}>
        {image.width} × {image.height}
      </span>}
      {!readOnly && <>
        <Button data-testid="taoffice-image-rotate-left" disabled={controlsDisabled || !canEdit} onClick={() => edit("rotate-left")}>
          {label("向左旋转", "Rotate left")}
        </Button>
        <Button data-testid="taoffice-image-rotate-right" disabled={controlsDisabled || !canEdit} onClick={() => edit("rotate-right")}>
          {label("向右旋转", "Rotate right")}
        </Button>
        <Button data-testid="taoffice-image-crop" disabled={controlsDisabled || !canEdit}
          onClick={(event) => setDialog({ kind: "crop", origin: event.currentTarget })}>
          {label("裁剪…", "Crop…")}
        </Button>
        <Button data-testid="taoffice-image-mark" disabled={controlsDisabled || !canEdit}
          onClick={(event) => setDialog({ kind: "mark", origin: event.currentTarget })}>
          {label("矩形标注…", "Annotate…")}
        </Button>
        <Button data-testid="taoffice-image-undo" variant="ghost" disabled={controlsDisabled || !editing.canUndo}
          onClick={() => void editing.undo()}>{label("撤销", "Undo")}</Button>
        <Button data-testid="taoffice-image-redo" variant="ghost" disabled={controlsDisabled || !editing.canRedo}
          onClick={() => void editing.redo()}>{label("重做", "Redo")}</Button>
        <select className="taomni-input" data-testid="taoffice-image-format" aria-label={label("副本格式", "Copy format")}
          value={editing.format} disabled={busy} onChange={(event) => editing.setFormat(event.target.value)}>
          <option value="png">PNG</option>
          <option value="jpg">JPEG</option>
        </select>
        <Button data-testid="taoffice-image-export" variant="primary" disabled={controlsDisabled}
          busy={busy && Boolean(saveOrigin.current)} onClick={(event) => save(event.currentTarget)}>
          {label("另存图像副本…", "Save image copy…")}
        </Button>
      </>}
    </div>
    {!readOnly && !canEdit && <p role="status">{label("已达到 64 次编辑的上限。可撤销、另存副本或重开继续编辑。", "The 64-edit limit has been reached. Undo an edit or save and reopen a copy.")}</p>}
    {editing.error && <p className="taoffice-image-failure" role="alert" data-testid="taoffice-image-raster-error">
      {errors[editing.error] ?? editing.error} {!image && <Button onClick={editing.retry}>{label("重试", "Retry")}</Button>}
    </p>}
    {busy && <p role="status">{label("正在处理图像…", "Processing image…")}</p>}
    {editing.output && <p role="status" data-testid="taoffice-image-raster-output">{editing.output}</p>}
    <div className="taoffice-image-canvas taoffice-raster-canvas" data-fit="true">
      {preview && <img data-testid="taoffice-raster-preview" alt={source.name} src={preview} />}
    </div>
    {dialog && image && <RasterOperationDialog kind={dialog.kind} origin={dialog.origin} label={label} image={image}
      busy={busy} onApply={editing.edit} onClose={() => setDialog(null)} />}
  </section>;
}
