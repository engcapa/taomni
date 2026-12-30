import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { readHeaderLocations, type HeaderLocations, type Span } from "../../lib/orchestration/languageHeader";
import { readHeadersLocations, type HeadersLocations, type HeadersReceipt } from "../../lib/orchestration/languageHeaders";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";
import type { JobRecord } from "../../lib/orchestration/workspaceJob";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { FleetHeaderNavigation } from "./FleetHeaderNavigation";
import { useDeadline } from "./FleetApproval";

interface Props {
  binding: OperationBinding;
  receipt?: HeadersReceipt;
  subscription: string;
  row: JobRecord;
  current: () => boolean;
}

export function FleetHeaderLocations({ binding, subscription, row, current, receipt }: Props) {
  const t = useT();
  const [snapshot, setSnapshot] = useState<HeaderLocations | HeadersLocations>();
  const [error, setError] = useState(false);
  const [busy, setBusy] = useState(false);
  const serial = useRef(0);
  const reading = useRef(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const expired = useDeadline(row.expiresAtMs);
  useLayoutEffect(() => () => { serial.current++; }, []);
  const grouped = row.view === "publicHeaders";
  const live = () => current() && row.expiresAtMs > Date.now()
    && useOrchestrationStore.getState().subscriptionId === subscription
    && (!grouped || useOrchestrationStore.getState().capabilities.includes("lsp.publicHeaders"));

  function close() {
    serial.current++;
    reading.current = false;
    setBusy(false);
    setSnapshot(undefined);
    setError(false);
    toggle.current?.focus({ preventScroll: true });
  }

  async function review() {
    if (reading.current || !live()) return;
    const attempt = ++serial.current;
    reading.current = true;
    setBusy(true);
    setError(false);
    try {
      const view = grouped ? await readHeadersLocations(binding, subscription, row, receipt)
        : await readHeaderLocations(binding, subscription, row);
      if (attempt === serial.current && live()) setSnapshot(view);
    } catch {
      if (attempt === serial.current && live()) setError(true);
    } finally {
      if (attempt === serial.current) {
        reading.current = false;
        setBusy(false);
        if (document.activeElement === document.body) toggle.current?.focus({ preventScroll: true });
      }
    }
  }

  const position = ({ start, end }: Span) => t("orchestration.headerPosition", {
    line: start.line + 1, from: start.character + 1, to: end.character,
  });
  const ranges = (items: Span[]) => items.length === 0
    ? <p>{t("orchestration.headerNoReferences")}</p>
    : <ol className="max-h-40 overflow-auto" tabIndex={0}>
        {items.map((v) => <li key={v.start.line + "-" + v.start.character}>{position(v)}</li>)}
      </ol>;

  if (expired) return null;
  return <div className="min-w-0 space-y-2" onKeyDown={(e) => {
    if ((snapshot || busy || error) && e.key === "Escape" && !e.nativeEvent.isComposing && e.keyCode !== 229) {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  }}>
    <Button data-testid="fleet-header-locations" ref={toggle} disabled={busy} busy={busy} aria-expanded={!!snapshot}
      onClick={() => snapshot ? close() : void review()}>
      {t(snapshot ? "orchestration.headerHide" : "orchestration.headerRead")}
    </Button>
    {error && <p role="alert">{t("orchestration.headerUnavailable")}</p>}
    {snapshot && <FleetHeaderNavigation binding={binding} subscription={subscription} row={row}
      locations={snapshot} current={live} />}
    {snapshot?.view === "publicHeaders" && <div data-testid="fleet-headers-snapshot" className="space-y-2 break-words">
      <p role="status">{t("orchestration.headerSelected", {
        identifier: snapshot.query.identifier, line: snapshot.query.position.line + 1, column: snapshot.query.position.character + 1,
      })}</p>
      <p>{t("orchestration.headersDefinition", {
        ordinal: snapshot.headerDefinition.ordinal, range: position(snapshot.headerDefinition.range),
      })}</p>
      <p>{t("orchestration.headersProjection")}</p>
      <p className="break-all font-mono">{t("orchestration.headerSourceHash", { sha: snapshot.sha256 })}</p>
      {snapshot.references && <>
        <h5 className="font-medium">{t("orchestration.headerSourceRanges")}</h5>
        {ranges(snapshot.references.source)}
      </>}
      <ol className="space-y-2">
        {snapshot.headerDigests.map((sha, index) => <li key={sha}>
          <p className="break-all font-mono">{t("orchestration.headersHash", { ordinal: index + 1, sha })}</p>
          {snapshot.references && <>
            <h5 className="font-medium">{t("orchestration.headersRanges", { ordinal: index + 1 })}</h5>
            {ranges(snapshot.references.headers[index])}
          </>}
        </li>)}
      </ol>
    </div>}
    {snapshot?.view === "publicHeader" && <div data-testid="fleet-header-snapshot" className="space-y-2 break-words">
      <p role="status">{t("orchestration.headerSelected", {
        identifier: snapshot.query.identifier, line: snapshot.query.position.line + 1, column: snapshot.query.position.character + 1,
      })}</p>
      <p>{t("orchestration.headerDefinition", { range: position(snapshot.headerDefinition) })}</p>
      <p>{t("orchestration.headerProjection")}</p>
      {snapshot.references && <>
        <h5 className="font-medium">{t("orchestration.headerSourceRanges")}</h5>
        {ranges(snapshot.references.source)}
        <h5 className="font-medium">{t("orchestration.headerRanges")}</h5>
        {ranges(snapshot.references.header)}
      </>}
      <p className="break-all font-mono">{t("orchestration.headerSourceHash", { sha: snapshot.sha256 })}</p>
      <p className="break-all font-mono">{t("orchestration.headerFileHash", { sha: snapshot.headerSha256 })}</p>
    </div>}
  </div>;
}
