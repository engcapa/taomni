import { FolderOpen } from "lucide-react";
import { useT } from "../../lib/i18n";
import { FloatingToolButton } from "../floating-toolbar/FloatingToolButton";

export function SftpFloatingButton({ onOpen }: { onOpen: () => void }) {
  const t = useT();
  return <FloatingToolButton onOpen={onOpen} testId="sftp-floating-button" label={t("terminal.sftpFloatingOpen")}
    hint={t("terminal.sftpFloatingDragHint")} storageKey="taomni.sftp.floatingPosition" defaultY={0.75}>
    <FolderOpen size={13} aria-hidden="true" />
    <span className="text-ui-caption leading-3">SFTP</span>
  </FloatingToolButton>;
}
