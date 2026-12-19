import { ModalSurface } from "../../ui/ModalSurface";
import { IconButton } from "../../ui/IconButton";
import { SessionEditorFooter } from "./SessionEditorFooter";
import { Bookmark, FileText, Folder, HelpCircle, Terminal as TerminalIcon, Wifi, X } from "lucide-react";
import type { SessionConfig } from "../../../lib/ipc";
import { LocalShellOptionsForm } from "../forms/LocalShellOptionsForm";
import { WslOptionsForm } from "../forms/WslOptionsForm";
import { SessionConnectionFields } from "./SessionConnectionFields";
import { SessionEditorSections } from "./SessionEditorSections";
import { PLANNED_CLIENT_PROTOS, PROTOS } from "./sessionPolicy";
import { useSessionEditorActions } from "./useSessionEditorActions";
import { useSessionEditorNavigation } from "./useSessionEditorNavigation";
import { useSessionEditorState } from "./useSessionEditorState";


export interface SessionEditorViewProps {
  navigation: ReturnType<typeof useSessionEditorNavigation>;
  form: ReturnType<typeof useSessionEditorState>;
  onClose: () => void;
  actions: ReturnType<typeof useSessionEditorActions>;
  session: SessionConfig | undefined;
  shortcuts: { cancel: string; save: string; test: string; };
}

export function SessionEditorView(props: SessionEditorViewProps) {
  const { navigation, form, onClose, actions, session } = props;
  return (
    <ModalSurface
      initialFocus="[data-testid=session-host], [data-testid=session-name], [data-testid=session-proto-shell][data-active=true]"
      aria-label={form.t(form.isEdit ? "sessionEditor2.titleEdit" : "sessionEditor2.titleNew")}
      className="taomni-modal"
      style={{ width: "fit-content", padding: 0, overflow: "visible", border: 0, background: "transparent" }}
      onKeyDown={navigation.onKeyDown}
      onCancel={onClose}
    >
      <div
        ref={navigation.containerRef}
        aria-busy={actions.saving}
        data-testid="session-editor"
        className="relative w-[1020px] max-w-[calc(100vw-24px)] max-h-[calc(100vh-24px)] flex flex-col rounded-[6px] shadow-2xl border overflow-hidden"
        style={{ background: "var(--taomni-panel-bg)", borderColor: "var(--taomni-chrome-border)", color: "var(--taomni-text)" }}
      >
        {/* Modal title bar */}
        <div
          ref={navigation.handleRef}
          className="min-h-[34px] flex items-center px-[14px] rounded-t-[5px] shrink-0 select-none"
          style={{
            background: "var(--taomni-chrome-bg)",
            color: "var(--taomni-text)",
          }}
        >
          <Bookmark className="w-3.5 h-3.5 mr-1.5" />
          <h2 className="text-ui-title font-semibold">
            {form.isEdit ? form.t("sessionEditor2.titleEdit") : form.t("sessionEditor2.titleNew")}
          </h2>
          <div className="ml-auto flex items-center gap-2 text-[length:var(--taomni-fs-small)] opacity-95">
            <IconButton
              data-testid="session-help"
              label={form.t("sessionEditor2.helpTitle")}
              className="grid size-[20px] place-items-center hover:bg-[var(--taomni-control-hover)] rounded"
              onClick={() => form.setTestResult({ ok: true, msg: form.t("sessionEditor2.helpMessage") })}
              type="button"
            >
              <HelpCircle className="w-3.5 h-3.5" />
            </IconButton>
            <IconButton
              data-testid="session-close"
              label={form.t("sessionEditor2.closeTitle")}
              className="grid size-[20px] place-items-center hover:bg-[var(--taomni-control-hover)] rounded"
              disabled={actions.saving}
              onClick={onClose}
              type="button"
            >
              <X className="w-3.5 h-3.5" />
            </IconButton>
          </div>
        </div>

        <div className="flex min-h-0 flex-1 flex-col overflow-y-auto" inert={actions.saving || actions.recovering}>
          {/* Protocol picker */}
          <div
            className="max-h-[min(210px,32vh)] overflow-y-auto overscroll-contain px-3 pt-3 pb-2 border-b shrink-0 taomni-scroll-y"
            style={{ borderColor: "var(--taomni-divider)" }}
          >
            <div className="flex flex-wrap gap-1">
              {PROTOS.map((p) => (
                <button
                  key={p.id}
                  data-testid={`session-proto-${p.id.toLowerCase()}`}
                  className="taomni-proto-btn"
                  data-active={form.proto === p.id}
                  data-client-status={PLANNED_CLIENT_PROTOS.has(p.id) ? "planned" : "active"}
                  title={PLANNED_CLIENT_PROTOS.has(p.id) ? form.t("sessionEditor2.plannedClientTitle", { proto: p.id }) : p.id}
                  onClick={() => actions.handleProtoChange(p.id)}
                  type="button"
                >
                  <span
                    style={{
                      color: form.proto === p.id ? "var(--taomni-accent)" : p.color,
                    }}
                  >
                    {p.icon}
                  </span>
                  <span>{p.id}</span>
                </button>
              ))}
            </div>
          </div>

          {/* Basic settings (blue header) */}
          {form.needsHost && !form.isMail && (
            <SessionConnectionFields
              t={form.t}
              proto={form.proto}
              host={form.host}
              setHost={form.setHost}
              handleHostPaste={actions.handleHostPaste}
              handleHostLookup={actions.handleHostLookup}
              specifyUser={form.specifyUser}
              setSpecifyUser={form.setSpecifyUser}
              username={form.username}
              setUsername={form.setUsername}
              port={form.port}
              setPort={form.setPort}
              hidePort={form.proto === "ClickHouse" && form.databaseForm.dbChProtocol.toLowerCase() !== "native"}
              isProxy={form.isProxy}
              isMail={form.isMail}
              password={form.password}
              passwordRef={form.passwordRef}
              setPassword={form.setPassword}
              setPasswordRef={form.setPasswordRef}
              vaultState={form.vaultState}
              saveInVault={form.saveInVault}
              setSaveInVault={form.setSaveInVault}
            />
          )}

          {form.isPlannedClient && (
            <div
              data-testid="session-planned-client-note"
              className="mx-4 mt-3 px-3 py-2 rounded border text-[length:var(--taomni-fs-body)]"
              style={{
                borderColor: "var(--taomni-input-border)",
                background: "var(--taomni-panel-bg)",
                color: "var(--taomni-text-muted)",
              }}
            >
              {form.t("sessionEditor2.plannedClientNote", { proto: form.proto })}
            </div>
          )}

          {/* Basic Serial settings — appears for the Serial protocol only */}
          {form.proto === "Serial" && (
            <div
              data-testid="session-serial-section"
              className="px-4 py-3 border-b shrink-0"
              style={{ borderColor: "var(--taomni-divider)", background: "var(--taomni-quick-bg)" }}
            >
              <div
                className="text-[length:var(--taomni-fs-body)] font-semibold mb-2 flex items-center gap-2"
                style={{ color: "var(--taomni-accent)" }}
              >
                <Wifi className="w-3.5 h-3.5" />
                {form.t("sessionEditor2.basicSerialTitle")}
              </div>
              <div className="grid grid-cols-12 gap-2 items-center">
                <label className="col-span-2 text-[length:var(--taomni-fs-body)] text-right" htmlFor="session-serial-device">
                  {form.t("sessionEditor2.serialDeviceLabel")}
                </label>
                <input
                  id="session-serial-device"
                  data-testid="session-serial-device"
                  className="taomni-input col-span-5"
                  value={form.serialDevice}
                  onChange={(e) => form.setSerialDevice(e.target.value)}
                  aria-label={form.t("sessionEditor2.serialDeviceLabel")}
                  placeholder={form.t("sessionEditor2.serialDevicePlaceholder")}
                />
                <label className="col-span-2 text-[length:var(--taomni-fs-body)] text-right" htmlFor="session-serial-baud">
                  {form.t("sessionEditor2.serialBaudLabel")}
                </label>
                <input
                  id="session-serial-baud"
                  data-testid="session-serial-baud"
                  className="taomni-input col-span-3"
                  value={form.serialBaud}
                  inputMode="numeric"
                  onChange={(e) => form.setSerialBaud(e.target.value)}
                  aria-label={form.t("sessionEditor2.serialBaudLabel")}
                  placeholder="115200"
                />
                <div className="col-span-12 text-[length:var(--taomni-fs-small)] text-[var(--taomni-text-muted)]">
                  {form.t("sessionEditor2.serialHint")}
                </div>
              </div>
            </div>
          )}

          {/* Basic File settings — appears for the File protocol only */}
          {form.proto === "File" && (
            <div
              className="px-4 py-3 border-b shrink-0"
              style={{ borderColor: "var(--taomni-divider)", background: "var(--taomni-quick-bg)" }}
            >
              <div
                className="text-[length:var(--taomni-fs-body)] font-semibold mb-2 flex items-center gap-2"
                style={{ color: "var(--taomni-accent)" }}
              >
                <FileText className="w-3.5 h-3.5" />
                {form.t("sessionEditor2.basicFileTitle")}
              </div>
              <div className="grid grid-cols-12 gap-2 items-center">
                <label className="col-span-2 text-[length:var(--taomni-fs-body)] text-right">
                  {form.t("sessionEditor2.fileTargetLabel")}
                </label>
                <div className="col-span-10 flex items-center gap-1">
                  <input
                    data-testid="session-file-target"
                    className="taomni-input flex-1"
                    value={form.host}
                    onChange={(e) => form.setHost(e.target.value)}
                    aria-label={form.t("sessionEditor2.fileTargetAria")}
                    placeholder={form.t("sessionEditor2.fileTargetPlaceholder")}
                  />
                  <IconButton
                    label={form.t("sessionEditor2.browseFolder")}
                    className="taomni-btn px-2"
                    onClick={() => void actions.handleBrowseFolderTarget()}
                    type="button"
                  >
                    <Folder className="w-3.5 h-3.5 inline -mt-0.5" />
                  </IconButton>
                  <IconButton
                    label={form.t("sessionEditor2.browseFile")}
                    className="taomni-btn px-2"
                    onClick={() => void actions.handleBrowseFileTarget()}
                    type="button"
                  >
                    <FileText className="w-3.5 h-3.5 inline -mt-0.5" />
                  </IconButton>
                </div>
                <div className="col-span-12 text-[length:var(--taomni-fs-small)] text-[var(--taomni-text-muted)]">
                  {form.t("sessionEditor2.fileTargetHint")}
                </div>
              </div>
            </div>
          )}

          {/* Basic Shell settings - appears for the local Shell protocol only */}
          {form.proto === "Shell" && (
            <div
              className="px-4 py-3 border-b shrink-0"
              style={{ borderColor: "var(--taomni-divider)", background: "var(--taomni-quick-bg)" }}
            >
              <div
                className="text-[length:var(--taomni-fs-body)] font-semibold mb-2 flex items-center gap-2"
                style={{ color: "var(--taomni-accent)" }}
              >
                <TerminalIcon className="w-3.5 h-3.5" />
                {form.t("sessionEditor2.localShellTitle")}
              </div>
              <LocalShellOptionsForm
                options={form.shellForm.localShellOptions}
                shells={form.shellForm.localShells}
                status={form.shellForm.localShellStatus}
                onChange={form.shellForm.setLocalShellOptions}
              />
            </div>
          )}

          {/* Basic WSL settings — appears for the WSL protocol only */}
          {form.proto === "WSL" && (
            <div
              data-testid="session-wsl-section"
              className="px-4 py-3 border-b shrink-0"
              style={{ borderColor: "var(--taomni-divider)", background: "var(--taomni-quick-bg)" }}
            >
              <div
                className="text-[length:var(--taomni-fs-body)] font-semibold mb-2 flex items-center gap-2"
                style={{ color: "var(--taomni-accent)" }}
              >
                <TerminalIcon className="w-3.5 h-3.5" />
                {form.t("wsl.options.title")}
              </div>
              <WslOptionsForm
                options={form.shellForm.wslOptions}
                distros={form.shellForm.wslDistros}
                status={form.shellForm.wslStatus}
                onChange={form.shellForm.setWslOptions}
              />
            </div>
          )}

          {/* Section tabs */}
          <div className="px-3 pt-2 flex flex-wrap shrink-0" style={{ background: "transparent" }}>
            {navigation.sectionTabs.map((t) => (
              <button
                key={t.id}
                data-testid={`session-section-${t.id}`}
                className="taomni-section-tab"
                data-active={navigation.activeSection === t.id}
                onClick={() => form.setSection(t.id)}
                type="button"
              >
                {t.icon}
                {t.label}
              </button>
            ))}
            <div className="flex-1 border-b" style={{ borderColor: "var(--taomni-input-border)" }} />
          </div>

          {/* Section body */}
          <SessionEditorSections
            navigation={navigation}
            form={form}
            actions={actions}
            session={session}
          />
        </div>
        <SessionEditorFooter {...props} />
      </div>
    </ModalSurface>
  );
}
