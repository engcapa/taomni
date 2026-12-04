import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";

const { React } = globalThis.__taomniHost;

export function WorkbookMergeConfirmation({ label, request, onClose, onConfirm }) {
  const splitting = request.confirmation === "unmerge";
  const action = splitting ? label("取消合并", "Unmerge") : label("合并", "Merge");
  return <Modal title={label("选区包含公式", "Selection contains formulas")} testId="taoffice-excel-merge-confirmation"
    initialFocus='[data-testid="taoffice-excel-merge-cancel"]' returnFocus={request.opener} onCancel={onClose}
    footer={<>
      <Button data-testid="taoffice-excel-merge-cancel" onClick={onClose}>{label("取消", "Cancel")}</Button>
      <Button data-testid="taoffice-excel-merge-continue" onClick={onConfirm}>{action}</Button>
    </>}>
    {splitting ? label("常规拆分将保留左上角的公式，其他单元格保持空白。", "Unmerge and keep the formula in the upper-left cell. The other cells will be empty.")
      : label("常规合并仅保留左上角的内容，将清除选区内其他值和公式。", "Merge and keep the upper-left cell. Other values and formulas in the selection will be cleared.")}
  </Modal>;
}
