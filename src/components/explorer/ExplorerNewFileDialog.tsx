import { useId, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { officeCreationUnavailable, officeFileTypes } from "../../lib/openFile/documentCreation";
import { usePluginFrontendRegistry } from "../../lib/usePluginFrontendRegistry";
import { Button } from "../ui/Button";
import { ModalSurface } from "../ui/ModalSurface";
import { explorerFileTypes, newFileNameError } from "./explorerFileTypes";
import { useExplorerLabels } from "./explorerLabels";
import type { ExplorerOperations } from "./useExplorerOperations";

export function ExplorerNewFileDialog({ operations }: { operations: ExplorerOperations }) {
  const label = useExplorerLabels();
  const preset = officeFileTypes.find(({ extension }) => extension === operations.newFile);
  const office = Boolean(preset) || operations.newFile === "taoffice";
  const registry = usePluginFrontendRegistry();
  const types = useMemo(() => office ? officeFileTypes.map(({ extension, zh, en }) => ({
    id: extension, title: `${label(zh, en)} (.${extension})`,
    name: `${label("新建", "New")} ${label(zh, en)}.${extension}`, group: "",
  })) : explorerFileTypes(label), [label, office]);
  const [type, setType] = useState<string>(preset?.extension ?? (office ? "docx" : "md"));
  const [name, setName] = useState(() => operations.suggestFileName(types.find((item) => item.id === type)!.name));
  const [attempted, setAttempted] = useState(false);
  const composing = useRef(false);
  const nameInput = useRef<HTMLInputElement>(null);
  const [opener] = useState<HTMLElement | null>(() => {
    const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    return (
      active?.closest(".ex-shell")?.querySelector<HTMLElement>('[data-testid="explorer-cmd-new"]') ??
      document.querySelector<HTMLElement>('.ex-shell [data-testid="explorer-cmd-new"]') ??
      active
    );
  });
  const titleId = useId();
  const messageId = useId();
  const extension = office ? officeFileTypes.find((item) => item.extension === type)?.extension : undefined;
  const unavailable = extension ? officeCreationUnavailable(extension, registry, label) : null;
  const error = newFileNameError(name, label, extension);
  const message = attempted && error || operations.newFileError;
  const close = () => { if (!operations.busy) operations.setNewFile(null); };
  const optionsFor = (group: string) => types.filter((item) => item.group === group)
    .map((item) => <option key={item.id} value={item.id}>{item.title}</option>);
  return createPortal(
    <ModalSurface
      className="ex-dialog taomni-modal"
      data-testid="explorer-new-file-dialog"
      aria-labelledby={titleId}
      initialFocus={preset ? '[data-testid="explorer-new-file-name"]' : '[data-testid="explorer-new-file-type"]'}
      returnFocus={opener}
      onCancel={close}
    >
      <form
        onCompositionStart={() => { composing.current = true; }}
        onCompositionEnd={() => { composing.current = false; }}
        onKeyDown={(event) => {
          if (event.key === "Enter" && (event.nativeEvent.isComposing || event.keyCode === 229)) event.preventDefault();
        }}
        onSubmit={(event) => {
          event.preventDefault();
          if (composing.current || unavailable || operations.busy) return;
          setAttempted(true);
          if (error) nameInput.current?.focus();
          else void operations.createFile(name, extension);
        }}
      >
        <h3 id={titleId}>{office ? label("新建 TaOffice 文件", "New TaOffice file") : label("新建文件", "New file")}</h3>
        <label className="ex-new-file-field">{label("文件类型", "File type")}
          <select data-testid="explorer-new-file-type" className="taomni-input" value={type} disabled={operations.busy} onChange={(event) => {
            const next = types.find((item) => item.id === event.target.value)!;
            setType(next.id); setName(operations.suggestFileName(next.name)); setAttempted(false);
            operations.setNewFileError("");
          }}>
            {office ? optionsFor("") : [...new Set(types.map((item) => item.group))].map((group) => <optgroup key={group} label={group}>
              {optionsFor(group)}
            </optgroup>)}
          </select>
        </label>
        <label className="ex-new-file-field">{label("文件名", "File name")}
          <input ref={nameInput} data-testid="explorer-new-file-name" className="taomni-input" value={name}
            disabled={operations.busy} spellCheck={false} aria-invalid={Boolean(message)} aria-describedby={message ? messageId : undefined}
            onChange={(event) => { setName(event.target.value); operations.setNewFileError(""); }} />
        </label>
        {unavailable && <p role="status" data-testid="explorer-new-file-unavailable">{unavailable}</p>}
        {operations.busy && <p role="status">{label("正在创建文件…", "Creating the file…")}</p>}
        {message && <p id={messageId} role="alert" data-testid="explorer-new-file-error">{message}</p>}
        <div className="ex-dialog-footer">
          <Button data-testid="explorer-new-file-cancel" disabled={operations.busy} onClick={close}>{label("取消", "Cancel")}</Button>
          <Button type="submit" variant="primary" data-testid="explorer-new-file-create" busy={operations.busy}
            disabled={Boolean(unavailable)}>{label("创建", "Create")}</Button>
        </div>
      </form>
    </ModalSurface>,
    document.body,
  );
}
