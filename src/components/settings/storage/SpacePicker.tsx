import { useEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { storage, type LocalStore, type Protection, type Space } from "../../../lib/storage";
import { supports, type ProviderDescriptor, type RecoveryMode } from "../../../lib/storageProviders";
import { securityError, type Scope } from "../../../lib/storageSecurity";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { Button } from "../../ui/Button";
import { Modal } from "../../ui/Modal";
import { backupInput } from "../backup/BackupRangeEditor";
import { LegacyRecoveryField } from "./RecoveryDialog";
import { SecurityPanel } from "./SecurityPanel";
import { LocationPicker, useLocation } from "./LocationPicker";
import type { SyncProps } from "./Datasets";

export interface Setup {
  scope: Scope;
  create?: boolean;
  target: HTMLElement;
}
interface Props extends SyncProps {
  connection: string;
  account: string;
  provider: ProviderDescriptor;
  spaces: Space[];
  stores: LocalStore[];
  select: (id: string) => void;
  setup: Setup;
  close: () => void;
}

// Every launch owns its target and draft. The parent remounts the entire
// project area on account changes, including any outstanding folder reads.
export function SpacePicker(props: Props) {
  const { connection, provider, account, disabled, setup, close, run, preview, select } = props;
  const { scope, target } = setup;
  const files = scope === "files";
  const t = useT();
  const [create, setCreate] = useState(setup.create);
  const [mode, setMode] = useState<RecoveryMode>();
  const [step, setStep] = useState(setup.create === false ? 2 : 1);
  const [protection, setProtection] = useState<Protection>("encrypted");
  const [code, setCode] = useState("");
  const [password, setPassword] = useState("");
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState("");
  const alive = useRef(false);
  const location = useLocation(connection, provider.id, setup.create === false);
  const { parent, path, folders, browse } = location;
  const managed = mode === "managed" && step === 2;
  const independent = supports(provider, scope, "independent", files && create ? protection : undefined);
  const shared = supports(provider, scope, "managed", "encrypted");
  const title = t("centralStorage." + (files ? create ? "create" : "join" : scope));
  const destination = [t(provider.labelKey), account, connection, t("centralStorage." + scope)].join(" / ");
  const label = [t("centralStorage.home"), ...path.map((f) => f.name), parent].filter(Boolean).join(" / ");
  const canSubmit = code.trim() && (!create || saved) && (scope !== "totp" || password.trim());
  const canAdvance = step === 1 ? !!mode : !!folders && (create || !!parent) && independent;

  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  function reset() {
    setError("");
    setCode("");
    setPassword("");
    setSaved(false);
  }
  async function discard(back: boolean) {
    if ((password || (!create && code)) && !await confirmAppDialog({ message: t("centralStorage.discardSetup"),
      confirmLabel: t("centralStorage.cancel") })) return;
    if (!alive.current) return;
    reset();
    if (!back) { close(); return; }
    if (step === 3) { setStep(2); return; }
    browse(null);
    setMode(undefined);
    setProtection("encrypted");
    setStep(1);
    setCreate(setup.create);
  }

  function next() {
    if (disabled || !canAdvance) return;
    if (step === 1) {
      if (mode === "independent") browse([]);
      setStep(2);
      return;
    }
    if (!create) { setStep(3); return; }
    void run(async () => {
      try {
        const value = await (scope === "files" ? storage.code() : storage.syncCode(scope));
        if (!alive.current) return;
        setCode(value);
        setStep(3);
      } catch (e) { if (alive.current) setError(securityError(t, e)); }
    });
  }

  function submit() {
    if (!canSubmit || disabled || create === undefined) return;
    setError("");
    void run(async () => {
      try {
        if (scope === "files") {
          const result = await storage.bind(connection, parent, code.trim(), create ? protection : null, provider.id);
          if (alive.current) select(result.id);
        } else {
          const result = await storage.pair({ op: "bind", dataset: scope, create, connection,
            folder: parent, code: code.trim(), password: scope === "totp" ? password : null });
          if (alive.current) preview(scope, target, result);
        }
        if (alive.current) close();
      } catch (e) {
        if (!alive.current) return;
        setPassword("");
        if (!create) setCode("");
        setError(securityError(t, e));
      }
    });
  }
  const focus = create === undefined ? "storage-dataset-create" : step === 1 ? "storage-independent"
    : managed ? "storage-security-discover" : step === 2 ? "storage-folder"
    : files ? create ? "storage-code-saved" : "storage-code"
    : create ? "storage-dataset-saved" : "storage-dataset-code";
  const codeId = files ? "storage-code" : "storage-dataset-code";
  return <Modal title={title} testId={files ? "storage-space-dialog" : "storage-dataset-dialog"}
    initialFocus={'[data-testid="' + focus + '"]'} returnFocus={target} onCancel={() => void discard(false)}
    footer={<>
      {(step === 3 || (step === 2 && (create || !files || managed)) || (create && !files)) &&
        <Button data-testid="storage-back" disabled={disabled} onClick={() => {
          if (managed && !create && files) { setMode(undefined); browse([]); }
          else void discard(true);
        }}>{t("centralStorage.previousStep")}</Button>}
      <Button data-testid={files ? "storage-bind-cancel" : "storage-dataset-cancel"}
        onClick={() => void discard(false)}>{t("centralStorage.cancel")}</Button>
      {step !== 3 && !managed && create !== undefined &&
        <Button variant="primary" data-testid="storage-next" disabled={disabled || !canAdvance} onClick={next}>{t("centralStorage.nextStep")}</Button>}
      {step === 3 && <Button variant="primary" data-testid={files ? "storage-bind" : "storage-dataset-bind"}
        disabled={disabled || !canSubmit} onClick={submit}>{files ? title : t("centralStorage.previewPair")}</Button>}
    </>}>
    <div className="space-y-3 break-words text-sm" aria-busy={disabled}>
      <p className="select-text break-all text-theme-muted">{destination}</p>
      {create === undefined ? <>
        <p>{t("centralStorage.selectAction")}</p>
        <div className="flex flex-wrap gap-2">
          <Button data-testid="storage-dataset-create" onClick={() => setCreate(true)}>{t("centralStorage.createDataset")}</Button>
          <Button data-testid="storage-dataset-join" onClick={() => { setCreate(false); setStep(2); browse([]); }}>{t("centralStorage.joinDataset")}</Button>
        </div>
      </> : <>
        <ol className="flex flex-wrap gap-3 text-xs">
          {["stepMode", "stepLocation", "stepConfirm"].map((v, i) => <li key={v} aria-current={step === i + 1 ? "step" : undefined}
            className={step === i + 1 ? "font-semibold text-theme-text" : "text-theme-muted"}>{t("centralStorage." + v)}</li>)}
        </ol>
        {step === 1 && <fieldset data-testid="storage-recovery-mode" className="grid gap-2" aria-required="true" role="radiogroup" aria-label={t("centralStorage.stepMode")}>
          {(["independent", "managed"] as const).map((choice) => {
            const allowed = choice === "independent" ? independent : shared;
            return <label key={choice} className="flex items-start gap-2 rounded-md border border-theme-border bg-theme-panel p-3">
              <input type="radio" name="storage-recovery" required aria-required="true" className="mt-1" checked={mode === choice}
                data-testid={"storage-" + choice} disabled={!allowed} onChange={() => setMode(choice)} />
              <span><strong>{t("centralStorage." + choice)}</strong>
                <span className="mt-1 block text-theme-muted">{t(!allowed ? "centralStorage.CAPABILITY_UNSUPPORTED"
                  : choice === "independent" ? "centralStorage.independentHint" : "centralStorage.managedHintV3")}</span>
              </span>
            </label>;
          })}
          {!mode && <p>{t("centralStorage.selectMode")}</p>}
        </fieldset>}
        {managed && <SecurityPanel {...props} provider={provider.id} registered project={scope} joining={!create}
          select={(id) => { select(id); close(); }} preview={(kind, _, result) => { preview(kind, target, result); close(); }} />}
        {step === 2 && !managed && <>
          <p>{t(create ? "centralStorage.folderHint" : "centralStorage.chooseFolder")}</p>
          <LocationPicker location={location} disabled={disabled} />
          {!create && shared && <Button data-testid="storage-join-managed" disabled={disabled}
            onClick={() => { browse(null); setMode("managed"); }}>{t("centralStorage.sharedJoin")}</Button>}
          {files && create && <>
            <label className="block">{t("centralStorage.protection")}
              <select data-testid="storage-space-mode" className={backupInput} value={protection} onChange={(e) => setProtection(e.target.value as Protection)}>
                <option value="encrypted">{t("centralStorage.encrypted")}</option>
                {supports(provider, "files", "independent", "original") && <option value="original">{t("centralStorage.original")}</option>}
              </select>
            </label>
            <p role="status">{t(protection === "encrypted" ? "centralStorage.privateHint" : "centralStorage.publicHint")}</p>
            {protection === "original" && <p className="text-ui-warning">{t("centralStorage.keepOriginal")}</p>}
          </>}
        </>}
        {step === 3 && <>
          <p className="select-text break-all">{label}</p>
          <p>{t("centralStorage.independent")} · {t("centralStorage." + (files && !create ? "protectionCheck" : protection))}</p>
          {!files && <p>{t(scope === "totp" ? "centralStorage.totpHint" : "centralStorage.notesHint")}</p>}
          {create ? <>
            <LegacyRecoveryField code={code} testId={codeId} />
            <p>{t("centralStorage.codeHint")}</p>
            <label className="flex items-center gap-2"><input type="checkbox" className="taomni-checkbox"
              data-testid={files ? "storage-code-saved" : "storage-dataset-saved"} checked={saved}
              onChange={(e) => setSaved(e.target.checked)} />{t("centralStorage.saved")}</label>
          </> : <label className="block">{t("centralStorage.code")} *
            <input data-testid={codeId} className={backupInput} type="password" autoComplete="off" required aria-required="true"
              spellCheck={false} value={code} onChange={(e) => setCode(e.target.value)} />
          </label>}
          {scope === "totp" && <label className="block">{t("centralStorage.master")} *
            <input type="password" required aria-required="true" data-testid="storage-dataset-password" className={backupInput}
              autoComplete="off" value={password} onChange={(e) => setPassword(e.target.value)} />
          </label>}
          {!canSubmit && <p>{t(create ? "centralStorage.waitSave" : "centralStorage.joinHint")}</p>}
        </>}
        <p className="rounded border border-theme-border p-2 text-xs text-theme-muted">{t("centralStorage.unchanged")}</p>
      </>}
      {error && <p role="alert" className="text-ui-danger">{error}</p>}
    </div>
  </Modal>;
}
