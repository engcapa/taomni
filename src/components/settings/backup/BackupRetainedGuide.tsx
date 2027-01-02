// Read-only offline instructions. No journal, path, digest or CLI reply
// enters this view. Each choice is discarded with its evidence branch.
import { useState } from "react";
import { useT } from "../../../lib/i18n";
import { BackupRetainedRecord } from "./BackupRetainedRecord";
import { BackupUnattributedNumbers } from "./BackupUnattributedNumbers";

function selection(el: HTMLSelectElement) {
  return el.selectedIndex < 0 ? "unknown" : el.value;
}

export function BackupRetainedGuide() {
  const t = useT();
  const [controls, setControls] = useState("");
  return (
    <>
      <p role="status" className="text-ui-warning">{t("orchestration.retainedPreserve")}</p>
      <p>{t("orchestration.restartRetainedHelp")}</p>
      <label className="block">{t("orchestration.retainedControls")}
        <select className="taomni-input w-full" data-testid="backup-retained-controls"
          value={controls} onChange={(event) => setControls(selection(event.currentTarget))}>
          <option value="">{t("orchestration.retainedChoose")}</option>
          <option value="absent">{t("orchestration.retainedAbsent")}</option>
          <option value="present">{t("orchestration.retainedPresent")}</option>
          <option value="unknown">{t("orchestration.retainedUnsure")}</option>
        </select>
      </label>
      {controls === "absent" ? <OriginalRecord /> : controls && (
        <p role="alert" className="text-ui-warning">{t("orchestration.retainedControlsStop")}</p>
      )}
    </>
  );
}

function OriginalRecord() {
  const t = useT();
  const [source, setSource] = useState("");
  return <>
    {source !== "identifiers" && <p>{t("orchestration.retainedBounds")}</p>}
    <label className="block">{t("orchestration.retainedSource")}
      <select className="taomni-input w-full" data-testid="backup-retained-source"
        value={source} onChange={(event) => setSource(selection(event.currentTarget))}>
        <option value="">{t("orchestration.retainedChoose")}</option>
        <option value="independent">{t("orchestration.retainedIndependent")}</option>
        <option value="identifiers">{t("orchestration.unattributedIdentifiers")}</option>
        <option value="derived">{t("orchestration.retainedDerived")}</option>
        <option value="unknown">{t("orchestration.retainedMissing")}</option>
      </select>
    </label>
    {source === "independent" ? <AccessHistory /> : source === "identifiers" ? <BackupUnattributedNumbers /> : source && (
      <p role="alert" className="text-ui-warning">{t("orchestration.retainedSourceStop")}</p>
    )}
  </>;
}

function AccessHistory() {
  const t = useT();
  const [history, setHistory] = useState("");
  return <>
    <label className="block">{t("orchestration.retainedHistory")}
      <select className="taomni-input w-full" data-testid="backup-retained-history"
        value={history} onChange={(event) => setHistory(selection(event.currentTarget))}>
        <option value="">{t("orchestration.retainedChoose")}</option>
        <option value="verified">{t("orchestration.retainedKnown")}</option>
        <option value="record">{t("orchestration.retainedRecordMissing")}</option>
        <option value="writable">{t("orchestration.retainedWritable")}</option>
        <option value="unknown">{t("orchestration.retainedUnsure")}</option>
      </select>
    </label>
    {history === "verified" ? <Comparison /> : history === "record" ? <BackupRetainedRecord /> : history && (
      <p role="alert" className="text-ui-warning">{t("orchestration.retainedHistoryStop")}</p>
    )}
  </>;
}

function Comparison() {
  const t = useT();
  const [result, setResult] = useState("");
  return <>
    {!result && <>
      <p>{t("orchestration.retainedOffline")}</p>
      <code className="block select-text whitespace-pre-wrap break-all" data-testid="backup-retained-comparison">
        {'taomni-cli orchestration profile-privacy --agent-retained-members --original-journal-stdin --commit-sha256 "<independent-digest>" --verified-independent-record --profile-dir "<data-directory>" --json'}
      </code>
    </>}
    <p>{t("orchestration.restartRetainedResult")}</p>
    <p>{t("orchestration.retainedMembers")}</p>
    <label className="block">{t("orchestration.retainedResult")}
      <select className="taomni-input w-full" data-testid="backup-retained-result"
        value={result} onChange={(event) => setResult(selection(event.currentTarget) || "unknown")}>
        <option value="" disabled>{t("orchestration.retainedChoose")}</option>
        <option value="private">{t("orchestration.retainedPrivate")}</option>
        <option value="shared">{t("orchestration.retainedShared")}</option>
        <option value="stream">{t("orchestration.retainedStream")}</option>
        <option value="blocked">{t("orchestration.retainedBlocked")}</option>
        <option value="unknown">{t("orchestration.retainedConflict")}</option>
      </select>
    </label>
    {result && <div className="space-y-2" data-testid="backup-retained-outcome">
      {result === "private" || result === "shared" ? <Publication key={result} shared={result === "shared"} /> : (
        <p role="alert" className="text-ui-warning">
          {t(result === "stream" ? "orchestration.retainedStreamStop" : "orchestration.retainedResultStop")}
        </p>
      )}
    </div>}
  </>;
}

function options(first: number, last: number) {
  return Array.from({ length: last - first + 1 }, (_, i) =>
    <option key={first + i} value={first + i}>{first + i}</option>);
}

// Stage::Closed requires the primary and every published companion.
// Earlier stages allow a prefix and cannot use this check.
function Publication({ shared }: { shared: boolean }) {
  const t = useT();
  const [members, setMembers] = useState("");
  const [published, setPublished] = useState("");
  const [guarded, setGuarded] = useState("");
  const [others, setOthers] = useState("");
  const agents = /^[1-4]$/.test(members) && /^[1-4]$/.test(published);
  const companions = /^[0-8]$/.test(guarded) && /^[0-8]$/.test(others);
  const conflict = (agents && members !== published) || (companions && guarded !== others);
  const choose = t("orchestration.retainedChoose");
  return <>
    <p>{t("orchestration.retainedPublicationCounts")}</p>
    <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
      <label className="min-w-0 break-all">{t("orchestration.retainedMemberCount")}
        <select className="taomni-input w-full" data-testid="backup-retained-members" value={members}
          onChange={(event) => setMembers(selection(event.currentTarget))}>
          <option value="">{choose}</option>{options(1, 4)}
        </select>
      </label>
      <label className="min-w-0 break-all">{t("orchestration.retainedPublishedCount")}
        <select className="taomni-input w-full" data-testid="backup-retained-published" value={published}
          onChange={(event) => setPublished(selection(event.currentTarget))}>
          <option value="">{choose}</option>{options(1, 4)}
        </select>
      </label>
      <label className="min-w-0 break-all">{t("orchestration.retainedGuardedCount")}
        <select className="taomni-input w-full" data-testid="backup-retained-guarded" value={guarded}
          onChange={(event) => setGuarded(selection(event.currentTarget))}>
          <option value="">{choose}</option>{options(0, 8)}
        </select>
      </label>
      <label className="min-w-0 break-all">{t("orchestration.retainedOtherCount")}
        <select className="taomni-input w-full" data-testid="backup-retained-guarded-published" value={others}
          onChange={(event) => setOthers(selection(event.currentTarget))}>
          <option value="">{choose}</option>{options(0, 8)}
        </select>
      </label>
    </div>
    <p role="status" className="text-ui-warning">
      {t(conflict ? "orchestration.retainedCountStop"
        : !agents || !companions ? "orchestration.retainedIncomplete"
          : shared ? "orchestration.retainedReadShared" : "orchestration.retainedConsistent")}
    </p>
  </>;
}
