import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal.tsx";

const { React } = globalThis.__taomniHost;

export function PdfPagePartition({ draft, sourceNumber, page, count, active, label, onPartitioned }) {
  const [request, setRequest] = React.useState(null);
  const [error, setError] = React.useState("");
  const description = React.useId();
  const merge = React.useRef(null);
  const extract = React.useRef(null);
  const focusMerge = React.useRef(false);
  const canMerge = Boolean(draft.detached.removed.length || draft.detached.split.length);
  const protection = Boolean(draft.protection.redact || draft.protection.sanitize || draft.markCount);
  const blocked = draft.saving || !draft.canExtract || count <= 1 || protection;
  const isSplit = request?.operation === "split";

  React.useLayoutEffect(() => {
    if (!request && active && canMerge && focusMerge.current) {
      focusMerge.current = false;
      merge.current?.focus();
    }
  }, [request, active, canMerge]);

  function open(operation, event) {
    setError("");
    setRequest({ operation, sourceNumber, page, count, opener: event.currentTarget });
  }

  async function savePart() {
    if (draft.exporting || !request) return;
    setError("");
    try {
      const remaining = await draft.exportPages(request.sourceNumber, request.operation);
      if (!remaining) return;
      focusMerge.current = true;
      onPartitioned(remaining);
      setRequest(null);
    } catch (reason) {
      setError(reason?.message ?? String(reason));
    }
  }

  return <>
    <div className="taoffice-pdf-form-actions" role="group" aria-label={label("合并与拆分", "Merge and split")}>
      <Button ref={extract} data-testid="taoffice-pdf-extract-page" disabled={blocked} aria-describedby={description}
        onClick={(event) => open("extract", event)}>{label("提取当前页…", "Extract current page…")}</Button>
      <Button data-testid="taoffice-pdf-split-document" disabled={blocked || page <= 1 || Boolean(draft.detached.split.length)}
        aria-describedby={description} onClick={(event) => open("split", event)}>{label("从当前页拆分…", "Split at current page…")}</Button>
      <Button ref={merge} data-testid="taoffice-pdf-merge-pages" disabled={!draft.canAssemble || !canMerge || draft.saving}
        aria-describedby={description} onClick={() => {
          draft.mergePages();
          requestAnimationFrame(() => {
            if (document.activeElement === document.body || document.activeElement === merge.current) {
              (extract.current?.disabled ? merge.current?.closest("section") : extract.current)?.focus();
            }
          });
        }}>{label("合并回文档", "Merge back into document")}</Button>
      <span id={description} data-testid="taoffice-pdf-partition-status" role="status">
        {partitionHint({ draft, protection, page, count, canMerge, label })}
      </span>
    </div>
    {active && request && <Modal testId="taoffice-pdf-partition-dialog"
      title={isSplit ? label("拆分文档", "Split document") : label("提取当前页", "Extract current page")}
      returnFocus={request.opener} initialFocus='[data-testid="taoffice-pdf-partition-cancel"]'
      onCancel={() => { if (!draft.exporting) setRequest(null); }}
      footer={<>
        <Button data-testid="taoffice-pdf-partition-cancel" disabled={draft.exporting}
          onClick={() => setRequest(null)}>{label("取消", "Cancel")}</Button>
        <Button data-testid="taoffice-pdf-partition-confirm" variant="primary" busy={draft.exporting}
          onClick={() => void savePart()}>{isSplit ? label("保存文档 B…", "Save part B…") : label("保存提取页…", "Save extracted page…")}</Button>
      </>}>
      {isSplit ? <dl data-testid="taoffice-pdf-partition-ranges">
        <dt>{label("文档 A · 当前文档", "Part A · current document")}</dt>
        <dd>{pageRange(1, request.page - 1, label)}</dd>
        <dt>{label("文档 B · 独立副本", "Part B · separate copy")}</dt>
        <dd>{pageRange(request.page, request.count, label)}</dd>
      </dl> : <p>{label(`第 ${request.page} 页将另存为独立副本。`, `Page ${request.page} will be saved as a separate copy.`)}</p>}
      <p>{label("副本保存成功后，页面才会移出当前文档。", "Pages move out of the current document when the copy is saved.")}</p>
      {draft.encrypted && <p>{label("当前文档保持加密。导出的副本无需密码。", "The current document stays encrypted. The export opens without a password.")}</p>}
      {error && <p role="alert" className="taoffice-pdf-error">{error}</p>}
    </Modal>}
  </>;
}

function pageRange(first, last, label) {
  return first === last ? label(`第 ${first} 页`, `Page ${first}`) : label(`第 ${first}–${last} 页`, `Pages ${first}–${last}`);
}

function partitionHint({ draft, protection, page, count, canMerge, label }) {
  if (protection) return label("先完成或撤销文档保护操作。", "Finish or undo protection changes before exporting pages.");
  if (!draft.canExtract) return label("当前 PDF 的权限不允许提取或拆分。", "The PDF permissions disallow extracting or splitting pages.");
  if (canMerge) return label("保存当前文档前可以合并移出的页面。", "You can merge the separated pages before saving this document.");
  if (count <= 1) return label("当前文档至少保留一页。", "Keep at least one page in the current document.");
  if (page === 1) return label("定位到第 2 页或之后再拆分。", "Go to page 2 or later to split the document.");
  return "";
}
