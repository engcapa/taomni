import { FlaskConical, RotateCcw, Save } from "lucide-react";
import { SESSION_ROOT_LABEL, folderOptionLabel } from "../../../lib/sessionPaths";
import { sessionCapabilities } from "../../../lib/sessionCapabilities";
import { Button } from "../../ui/Button";
import { useViewerLabels } from "../../viewer/viewerLabels";
import type { SessionEditorViewProps } from "./SessionEditorView";
import { protoToSessionType } from "./sessionPolicy";

export function SessionEditorFooter({ form, actions, shortcuts, onClose }: SessionEditorViewProps) {
  const label = useViewerLabels();
  const locked = actions.saving || actions.recovering;
  const detachable = sessionCapabilities(protoToSessionType(form.proto)).detachedWindow;
  return (
    <div
      className="flex max-h-[52vh] shrink-0 flex-wrap gap-1.5 overflow-y-auto border-t px-3 py-2"
      style={{ background: "var(--taomni-quick-bg)", borderColor: "var(--taomni-divider)" }}
    >
      <div className="flex w-full min-w-0 flex-wrap items-center gap-2">
        {form.isSSH && form.needsHost && (
          <button
            className="taomni-btn shrink-0 flex items-center gap-1.5"
            data-testid="session-test-connection"
            onClick={actions.handleTestConnection}
            disabled={form.testing || locked}
            type="button"
            aria-label={form.testing ? form.t("sessionEditor2.testing") : form.t("sessionEditor2.testConnection")}
          >
            <FlaskConical className="w-3.5 h-3.5" />
            {form.testing ? form.t("sessionEditor2.testing") : form.t("sessionEditor2.testConnection")}{shortcuts.test}
          </button>
        )}
        {form.isDb && (
          <button
            className="taomni-btn shrink-0 flex items-center gap-1.5"
            data-testid="db-test-connection"
            onClick={() => void actions.handleTestDbConnection()}
            disabled={form.testing || locked}
            type="button"
            aria-label={form.testing ? form.t("sessionEditor2.testing") : form.t("sessionEditor2.testConnection")}
          >
            <FlaskConical className="w-3.5 h-3.5" />
            {form.testing ? form.t("sessionEditor2.testing") : form.t("sessionEditor2.testConnection")}{shortcuts.test}
          </button>
        )}
        {form.isHBase && (
          <button
            className="taomni-btn shrink-0 flex items-center gap-1.5"
            data-testid="hbase-test-connection"
            onClick={() => void actions.handleTestHBaseConnection()}
            disabled={form.testing || locked}
            type="button"
            aria-label={form.testing ? form.t("sessionEditor2.testing") : form.t("sessionEditor2.testConnection")}
          >
            <FlaskConical className="w-3.5 h-3.5" />
            {form.testing ? form.t("sessionEditor2.testing") : form.t("sessionEditor2.testConnection")}{shortcuts.test}
          </button>
        )}
        {form.isProxy && (
          <button
            className="taomni-btn shrink-0 flex items-center gap-1.5"
            data-testid="proxy-test-connection"
            onClick={() => void actions.handleTestProxyConnection()}
            disabled={form.testing || locked}
            type="button"
            aria-label={form.testing ? form.t("sessionEditor2.proxyTestTesting") : form.t("sessionEditor2.proxyTestBtn")}
          >
            <FlaskConical className="w-3.5 h-3.5" />
            {form.testing ? form.t("sessionEditor2.proxyTestTesting") : form.t("sessionEditor2.proxyTestBtn")}{shortcuts.test}
          </button>
        )}
        <button disabled={locked} data-testid="session-save-template" className="taomni-btn shrink-0 flex items-center gap-1.5" type="button" onClick={() => void actions.handleSaveTemplate()}>
          <Save className="w-3.5 h-3.5" /> {form.t("sessionEditor2.saveTemplate")}
        </button>
        <button disabled={locked} data-testid="session-reset" className="taomni-btn shrink-0 flex items-center gap-1.5" type="button" onClick={actions.handleReset}>
          <RotateCcw className="w-3.5 h-3.5" /> {form.t("sessionEditor2.reset")}
        </button>

        {(form.testResult || form.saveError) && (
          <span
            role="alert" className="text-ui-small min-w-0 break-words"
            title={form.saveError ?? form.testResult?.msg}
            style={{ color: form.testResult?.ok && !form.saveError ? "var(--taomni-success-text)" : "var(--taomni-danger-text)" }}
            data-testid="session-test-result-summary"
          >
            {form.saveError ?? form.testResult?.msg}
          </span>
        )}

        <span
          className="min-w-0 basis-40 flex-1 truncate text-[length:var(--taomni-fs-small)] text-[var(--taomni-text-muted)]"
          title={`${form.t("sessionEditor2.willBeSavedTo")} ${form.groupPath ? folderOptionLabel(form.groupPath) : SESSION_ROOT_LABEL} / ${form.name || form.host || "..."}`}
        >
          {form.t("sessionEditor2.willBeSavedTo")}{" "}
          <span className="taomni-mono">
            {form.groupPath ? folderOptionLabel(form.groupPath) : SESSION_ROOT_LABEL} / {form.name || form.host || "..."}
          </span>
        </span>
      </div>

      <div className="flex w-full shrink-0 flex-wrap items-center justify-end gap-2 border-t border-[var(--taomni-divider)] pt-2">
        {!form.isEdit && <span className="mr-auto min-w-40 flex-1 text-ui-small text-[var(--taomni-text-muted)]">
          {actions.saving ? label("正在保存，请稍候。", "Saving. Please wait.")
            : label("仅本次打开，不更改启动偏好。", "Startup preferences stay unchanged.")}
        </span>}
        {form.isEdit && (
          <button
            data-testid="session-delete-editor"
            className="taomni-btn"
            disabled={actions.saving}
            onClick={actions.handleDelete}
            type="button"
            style={{ color: "var(--taomni-danger-text)" }}
          >
            {form.t("sessionEditor2.delete")}
          </button>
        )}
        <Button
          data-testid="session-cancel"
          disabled={actions.saving}
          onClick={onClose}
          aria-label={form.t("sessionEditor2.cancel")}
        >
          {form.t("sessionEditor2.cancel")}{shortcuts.cancel}
        </Button>
        {!form.isEdit && !actions.recovering && <>
          <Button data-testid="session-create-open" busy={actions.savingIntent === "main"}
            disabled={actions.saving} onClick={() => void actions.handleSave("main")}>
            {label("创建并打开", "Create and open")}
          </Button>
          {detachable && <Button data-testid="session-create-detached" busy={actions.savingIntent === "detached"}
            disabled={actions.saving} onClick={() => void actions.handleSave("detached")}>
            {label("创建并在独立窗口打开", "Create and open in new window")}
          </Button>}
        </>}
        <Button data-testid="session-save" variant="primary"
          busy={actions.saving && (actions.recovering || actions.savingIntent === "save")}
          disabled={actions.saving} onClick={() => void actions.handleSave("save")}>
          {actions.recovering ? label("重试刷新", "Retry refresh")
            : form.isEdit ? form.t("sessionEditor2.ok") : label("仅创建", "Create only")}
          <span aria-hidden="true" className="ml-1">{shortcuts.save}</span>
        </Button>
      </div>
    </div>
  );
}
