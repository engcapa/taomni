import { useCallback, useEffect, useRef, useState } from "react";
import {
  ensureLegacyHtmlPreferencesMigrated, LOCAL_HTML_MIGRATION_EVENT,
  readLegacyHtmlMigrationNotice, type LegacyHtmlMigrationNotice,
} from "../../../lib/browser/localHtmlPreferences";
import type { BrowserPreferences } from "../../../lib/ipc/browser";

function readback(notice: LegacyHtmlMigrationNotice, current: BrowserPreferences) {
  if (notice.status !== "migrated" && notice.status !== "partial") return "none";
  if (!notice.owner || notice.owner !== current.regularOwner || !Number.isSafeInteger(notice.revision)
      || notice.revision! < 0) return "historical";
  return current.revision >= notice.revision! ? "current" : "pending";
}

/** A committed marker is history, not the mounted profile's confirmed controls. */
export function useBrowserMigrationNotice(preferences: BrowserPreferences, onChanged: () => void) {
  const [notice, setNotice] = useState<LegacyHtmlMigrationNotice>(readLegacyHtmlMigrationNotice);
  const [retrying, setRetrying] = useState(false);
  const latest = useRef(preferences);
  latest.current = preferences;
  const requested = useRef<string | undefined>(undefined);
  const status = readback(notice, preferences);

  useEffect(() => {
    let active = true, events = 0;
    const handle = (event: Event) => {
      const detail = (event as CustomEvent<LegacyHtmlMigrationNotice>).detail;
      if (detail) { events++; setNotice(detail); }
    };
    window.addEventListener(LOCAL_HTML_MIGRATION_EVENT, handle);
    void ensureLegacyHtmlPreferencesMigrated(latest.current).then(result => {
      if (active && events === 0) setNotice(result.notice);
    }).catch(() => undefined);
    return () => { active = false; window.removeEventListener(LOCAL_HTML_MIGRATION_EVENT, handle); };
  }, []);

  useEffect(() => {
    if (status !== "pending") return;
    const key = JSON.stringify([notice.owner, notice.revision]);
    if (requested.current !== key) { requested.current = key; onChanged(); }
  }, [status, notice.owner, notice.revision, onChanged]);

  const retry = useCallback(async () => {
    setRetrying(true);
    try { setNotice((await ensureLegacyHtmlPreferencesMigrated(latest.current)).notice); }
    finally { setRetrying(false); }
  }, []);

  return { notice, retrying, retry, readback: status };
}
