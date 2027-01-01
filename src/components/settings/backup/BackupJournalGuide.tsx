// A restore journal can prevent the desktop from starting. Explain the
// standalone offline path without collecting a pathname, token or receipt.
import { useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { Button } from "../../ui/Button";
import { BackupClosedGuide } from "./BackupClosedGuide";
import { BackupJournalMember } from "./BackupJournalMember";
import { BackupPublishedGuide } from "./BackupPublishedGuide";
import { BackupReplacedGuide } from "./BackupReplacedGuide";
import { BackupOriginalCopies } from "./BackupOriginalCopies";
import { BackupRotationGuide } from "./BackupRotationGuide";
import { BackupStagedCompanionGuide, BackupStagedRemainderGuide } from "./BackupStagedRemainderGuide";
import { BackupStagedOrdinalGuide } from "./BackupStagedOrdinalGuide";
import { BackupStagedGroupGuide } from "./BackupStagedGroupGuide";
import { BackupStagedTailGuide } from "./BackupStagedTailGuide";
import { BackupUncommittedInputs } from "./BackupUncommittedInputs";
import { BackupUncommittedGuide } from "./BackupUncommittedGuide";

// Recovery may have stopped before the GUI could open. Keep these
// explanations independent of the permission-only CLI templates.
const failures = {
  controls: ["orchestration.restartControls", "orchestration.restartControlsHelp"],
  inventory: ["orchestration.restartInventory", "orchestration.restartInventoryHelp"],
  saved: ["orchestration.restartSaved", "orchestration.restartSavedHelp"],
  legacy: ["orchestration.restartLegacy", "orchestration.restartLegacyHelp"],
  orphaned: ["orchestration.restartOrphaned", "orchestration.restartOrphanedHelp"],
  retained: ["orchestration.restartRetained", "orchestration.restartRetainedHelp"],
  primary: ["orchestration.restartPrimary", "orchestration.restartPrimaryHelp"],
  rotation: ["orchestration.restartRotation", "orchestration.restartRotationHelp"],
  cleanup: ["orchestration.restartCleanup", "orchestration.restartCleanupHelp"],
  changed: ["orchestration.restartChanged", "orchestration.restartChangedHelp"],
} as const;

export function BackupJournalGuide() {
  const t = useT();
  const id = useId();
  const action = useRef<HTMLButtonElement>(null);
  const choice = useRef<HTMLSelectElement>(null);
  const [open, setOpen] = useState(false);
  const [phase, setPhase] = useState("before");
  const [failure, setFailure] = useState("");
  const [result, setResult] = useState("");

  useLayoutEffect(() => {
    if (open) choice.current?.focus();
  }, [open]);

  const close = () => {
    setResult("");
    setFailure("");
    setOpen(false);
    setPhase("before");
    action.current?.focus();
  };

  return (
    <div className="space-y-2" onKeyDown={(event) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.nativeEvent.isComposing
        || event.nativeEvent.keyCode === 229) return;
      if (event.repeat || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) {
        event.stopPropagation();
        return;
      }
      if (open) {
        event.preventDefault();
        event.stopPropagation();
        close();
      }
    }}>
      <Button ref={action} data-testid="backup-journal-toggle"
        aria-expanded={open} aria-controls={open ? id : undefined}
        onClick={() => open ? close() : setOpen(true)}>
        {t(open ? "orchestration.journalClose" : "orchestration.journalGuide")}
      </Button>
      {open && (
        <div id={id} className="space-y-2 break-words" data-testid="backup-journal-guide">
          <p data-testid="backup-restart-scope">{t("orchestration.restartScope")}</p>
          <label className="block">{t("orchestration.restartProblem")}
            <select className="taomni-input w-full" data-testid="backup-restart-problem"
              value={failure} onChange={(event) => {
                setPhase("before");
                setResult("");
                // Only the explicit no-failure option may restore the templates.
                setFailure(event.currentTarget.selectedIndex < 0 ? "controls" : event.currentTarget.value);
              }}>
              <option value="">{t("orchestration.restartOther")}</option>
              {Object.entries(failures).map(([key, [label]]) => (
                <option key={key} value={key}>{t(label)}</option>
              ))}
            </select>
          </label>
          {failure ? (
            <div role="status" className="space-y-2" data-testid="backup-restart-stop">
              <p className="text-ui-warning">{t("orchestration.restartStop")}</p>
              {Object.hasOwn(failures, failure) && <p>{t(failures[failure as keyof typeof failures][1])}</p>}
              {failure === "retained" && <>
                <code className="block select-text whitespace-pre-wrap break-all" data-testid="backup-retained-comparison">
                  {'taomni-cli orchestration profile-privacy --agent-retained-members --original-journal-stdin --commit-sha256 "<independent-digest>" --verified-independent-record --profile-dir "<data-directory>" --json'}
                </code>
                <p>{t("orchestration.restartRetainedResult")}</p>
              </>}
              <p>{t("orchestration.restartHistory")}</p>
            </div>
          ) : <>
            <label className="block">{t("orchestration.rotationStage")}
              <select className="taomni-input w-full" data-testid="backup-journal-phase"
                value={phase} onChange={(event) => {
                  setResult("");
                  if (event.currentTarget.selectedIndex < 0) {
                    setPhase("before");
                    setFailure("controls");
                  } else setPhase(event.currentTarget.value);
                }}>
                <option value="before">{t("orchestration.rotationBefore")}</option>
                <option value="inputs">{t("orchestration.inputReviewPhase")}</option>
                <option value="firstInputs">{t("orchestration.inputEmptyPhase")}</option>
                <option value="original">{t("orchestration.originalCopyPhase")}</option>
                <option value="partial">{t("orchestration.rotationPartial")}</option>
                <option value="published">{t("orchestration.publicationFinished")}</option>
                <option value="remainder">{t("orchestration.remainderPhase")}</option>
                <option value="companion">{t("orchestration.stageCompanionPhase")}</option>
                <option value="copies">{t("orchestration.stagedCopyPhase")}</option>
                <option value="ordinal">{t("orchestration.stageOrdinalPhase")}</option>
                <option value="group">{t("orchestration.stageGroupPhase")}</option>
                <option value="tail">{t("orchestration.stageTailPhase")}</option>
                <option value="closed">{t("orchestration.closedPhase")}</option>
                <option value="uncommitted">{t("orchestration.uncommittedPhase")}</option>
                <option value="replaced">{t("orchestration.replacedPhase")}</option>
              </select>
            </label>
            <p>{t(phase === "closed" ? "orchestration.closedScope"
              : phase === "remainder" ? "orchestration.remainderScope"
              : phase === "companion" ? "orchestration.stageCompanionScope"
              : phase === "copies" ? "orchestration.stagedCopyScope"
              : phase === "ordinal" ? "orchestration.stageOrdinalScope"
              : phase === "group" ? "orchestration.stageGroupScope"
              : phase === "tail" ? "orchestration.stageTailScope"
              : phase === "inputs" ? "orchestration.inputReviewScope"
              : phase === "firstInputs" ? "orchestration.inputEmptyScope"
              : phase === "original" ? "orchestration.originalCopyScope"
              : phase === "replaced" ? "orchestration.replacedScope"
              : phase === "uncommitted" ? "orchestration.uncommittedScope"
              : phase === "published" ? "orchestration.publicationScope"
              : phase === "partial" ? "orchestration.rotationScope" : "orchestration.journalScope")}</p>
            <p className="text-ui-warning" data-testid="backup-journal-trust">{t("orchestration.journalTrust")}</p>
            <p>{t("orchestration.journalPreview")}</p>
            {phase === "closed" ? <BackupClosedGuide />
              : phase === "inputs" ? <BackupUncommittedInputs />
              : phase === "firstInputs" ? <BackupUncommittedInputs key="firstInputs" first />
              : phase === "original" ? <BackupOriginalCopies />
              : phase === "remainder" ? <BackupStagedRemainderGuide />
              : phase === "companion" ? <BackupStagedCompanionGuide />
              : phase === "copies" ? <BackupStagedOrdinalGuide key="copies" copies />
              : phase === "ordinal" ? <BackupStagedOrdinalGuide key="ordinal" />
              : phase === "group" ? <BackupStagedGroupGuide />
              : phase === "tail" ? <BackupStagedTailGuide />
              : phase === "replaced" ? <BackupReplacedGuide />
              : phase === "uncommitted" ? <BackupUncommittedGuide />
              : phase === "published" ? <BackupPublishedGuide /> : phase === "partial" ? <BackupRotationGuide /> : phase === "before" && (
              <>
                <code className="block select-text break-all" data-testid="backup-journal-command">
                  {'taomni-cli orchestration profile-privacy --agent-journal-members --profile-dir "<data-directory>" --json'}
                </code>
                <label className="block">{t("orchestration.journalLabel")}
                  <select className="taomni-input w-full" ref={choice}
                    data-testid="backup-journal-result" value={result} onChange={(event) => setResult(event.target.value)}>
                    <option value="">{t("orchestration.journalChoose")}</option>
                    <option value="eligible">{t("orchestration.journalFresh")}</option>
                    <option value="conflict">{t("orchestration.journalTemplateConflict")}</option>
                    <option value="blocked">{t("orchestration.journalBlocked")}</option>
                    <option value="changed">{t("orchestration.journalChanged")}</option>
                    <option value="incomplete">{t("orchestration.journalIncomplete")}</option>
                    <option value="applied">{t("orchestration.journalApplied")}</option>
                    <option value="verified">{t("orchestration.journalVerified")}</option>
                  </select>
                </label>
                {result && (
                  <div className="space-y-2" role={result === "eligible" ? undefined : "status"} data-testid="backup-journal-next">
                    {result === "eligible" && <BackupJournalMember />}
                    {result === "conflict" && <p className="text-ui-warning">{t("orchestration.journalTemplateStop")}</p>}
                    {result === "blocked" && <p className="text-ui-warning">{t("orchestration.journalBlockedHelp")}</p>}
                    {result === "changed" && <p>{t("orchestration.journalChangedHelp")}</p>}
                    {result === "incomplete" && <p className="text-ui-warning">{t("orchestration.journalIncompleteHelp")}</p>}
                    {result === "applied" && <p>{t("orchestration.journalAppliedHelp")}</p>}
                    {result === "verified" && <p>{t("orchestration.journalVerifiedHelp")}</p>}
                  </div>
                )}
              </>
            )}
          </>}
        </div>
      )}
    </div>
  );
}
