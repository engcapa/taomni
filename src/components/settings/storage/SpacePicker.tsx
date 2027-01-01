import { useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { storage, type Folder, type Protection, type Space, type LocalStore } from "../../../lib/storage";
import { Button } from "../../ui/Button";
import { Modal } from "../../ui/Modal";
import { backupInput } from "../backup/BackupRangeEditor";
import { LegacyRecoveryField } from "./RecoveryDialog";
import { SecurityPanel } from "./SecurityPanel";
import { MigrationPanel } from "./MigrationPanel";
import { PairDataset, type SyncProps } from "./Datasets";
import type { Task } from "./StoragePanel";

interface Props extends SyncProps {
  connection: string;
  account: string;
  spaces: Space[];
  stores: LocalStore[];
  disabled: boolean;
  run: Task;
  select: (id: string) => void;
}

export function SpacePicker({ connection, account, spaces, stores, disabled, run, select, datasets, preview }: Props) {
  const t = useT();
  const [folders, setFolders] = useState<Folder[]>();
  const [path, setPath] = useState<Folder[]>([]);
  const [mode, setMode] = useState<Protection | "join">();
  const [code, setCode] = useState("");
  const [saved, setSaved] = useState(false);
  const trigger = useRef<HTMLElement | null>(null);
  const folder = folders ? path.at(-1) : undefined;
  const parent = folder?.token ?? "";
  const breadcrumb = [t("centralStorage.home"), ...(folders ? path.map((f) => f.name) : [])].join(" / ");

  function browse(next: Folder[]) {
    void run(async () => {
      const result = await storage.folders(connection, next.at(-1)?.token ?? "");
      setFolders(result); setPath(next);
    });
  }

  function close() {
    setCode(""); setMode(undefined); setSaved(false);
  }

  return <div className="space-y-2">
    {account && <SecurityPanel key={JSON.stringify([account, parent])} connection={account} registered={!!connection}
      {...{ parent, breadcrumb, spaces, stores, datasets, disabled, run, select, preview }} />}
    <MigrationPanel {...{ connection, folder, datasets, disabled, run, preview }} />
    {connection && <Button data-testid="storage-browse" disabled={disabled} onClick={() => folders ? setFolders(undefined) : browse([])}>{t(folders ? "centralStorage.close" : "centralStorage.folders")}</Button>}
    {folders && <div className="space-y-2 rounded-md border border-theme-border p-3">
      <p>{t("centralStorage.folderHint")}</p>
      <div className="flex flex-wrap items-center gap-2">
        {parent && <Button data-testid="storage-up" disabled={disabled} onClick={() => browse(path.slice(0, -1))}>{t("centralStorage.parent")}</Button>}
        <strong className="break-all">{breadcrumb}</strong>
      </div>
      <div className="max-h-48 space-y-1 overflow-y-auto">
        {folders.map((folder) => <div key={folder.token}><Button variant="link" data-testid="storage-folder" disabled={disabled} onClick={() => browse([...path, folder])}>
          <span className="whitespace-normal break-all">{folder.name} · {folder.token.slice(-6)}</span>
        </Button></div>)}
        {!folders.length && <p className="text-theme-muted">{t("centralStorage.emptyFolders")}</p>}
      </div>
      <div className="flex flex-wrap gap-2">
        <Button data-testid="storage-create" disabled={disabled} onClick={(e) => {
          trigger.current = e.currentTarget;
          void run(async () => { setCode(await storage.code()); setMode("encrypted"); });
        }}>{t("centralStorage.useHere")}</Button>
        {parent && <Button data-testid="storage-join" disabled={disabled} onClick={(e) => { trigger.current = e.currentTarget; setMode("join"); }}>{t("centralStorage.joinHere")}</Button>}
      </div>
      <PairDataset {...{ connection, folder, disabled, run, datasets, preview }} />
    </div>}
    {mode && <Modal title={t(mode === "join" ? "centralStorage.join" : "centralStorage.create")} testId="storage-space-dialog" initialFocus={mode === "join" ? "input" : "select"} returnFocus={trigger.current} onCancel={close}
      footer={<>
        <Button data-testid="storage-bind-cancel" onClick={close}>{t("centralStorage.cancel")}</Button>
        <Button variant="primary" data-testid="storage-bind" disabled={disabled || !code.trim() || (mode !== "join" && !saved)} onClick={() => {
          const secret = code.trim();
          close();
          void run(async () => {
            const result = await storage.bind(connection, parent, secret, mode === "join" ? null : mode);
            select(result.id); setFolders(undefined);
          });
        }}>{t(mode === "join" ? "centralStorage.join" : "centralStorage.create")}</Button>
      </>}>
      <div className="space-y-3 text-sm">
        {mode !== "join" && <>
          <label className="block">{t("centralStorage.protection")}
            <select data-testid="storage-space-mode" className={backupInput} value={mode} onChange={(e) => setMode(e.target.value as Protection)}>
              <option value="encrypted">{t("centralStorage.encrypted")}</option>
              <option value="original">{t("centralStorage.original")}</option>
            </select>
          </label>
          <p role="status">{t(mode === "encrypted" ? "centralStorage.privateHint" : "centralStorage.publicHint")}</p>
        </>}
        {mode !== "join" ? <LegacyRecoveryField code={code} testId="storage-code" /> : <label className="block">{t("centralStorage.code")} *
          <input data-testid="storage-code" className={backupInput} type="password" required aria-required="true" spellCheck={false} autoComplete="off" value={code} onChange={(e) => setCode(e.target.value)} />
        </label>}
        {mode !== "join" && <>
          <p>{t("centralStorage.codeHint")}</p>
          <label className="flex items-center gap-2"><input type="checkbox" data-testid="storage-code-saved" checked={saved} onChange={(e) => setSaved(e.target.checked)} />{t("centralStorage.saved")}</label>
        </>}
      </div>
    </Modal>}
  </div>;
}
