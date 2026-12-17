import { useCallback, useEffect, useState } from "react";
import {
  ensureLegacyHtmlPreferencesMigrated,
  LOCAL_HTML_MIGRATION_EVENT,
  readLegacyHtmlMigrationNotice,
  type LegacyHtmlMigrationNotice,
} from "../../../lib/browser/localHtmlPreferences";

/**
 * Bridges the one-time legacy HTML preference migration (html-dev) to the
 * settings panel: triggers the idempotent migration, follows its event, and
 * exposes the committed/failed notice plus a retry entry.
 */
export function useBrowserMigrationNotice(onMigrated: () => void) {
  const [notice, setNotice] = useState<LegacyHtmlMigrationNotice>(() => readLegacyHtmlMigrationNotice());
  const [retrying, setRetrying] = useState(false);

  useEffect(() => {
    let active = true;
    const handle = (event: Event) => {
      const detail = (event as CustomEvent<LegacyHtmlMigrationNotice>).detail;
      if (!detail) return;
      setNotice(detail);
      // "none" is the routine no-legacy-data path; it must not trigger an
      // extra preference re-read on every Settings open.
      if (detail.status !== "none") onMigrated();
    };
    window.addEventListener(LOCAL_HTML_MIGRATION_EVENT, handle as EventListener);
    void ensureLegacyHtmlPreferencesMigrated().then((result) => {
      if (!active) return;
      setNotice(result.notice);
      if (result.status === "migrated") onMigrated();
    }).catch(() => undefined);
    return () => {
      active = false;
      window.removeEventListener(LOCAL_HTML_MIGRATION_EVENT, handle as EventListener);
    };
  }, [onMigrated]);

  const retry = useCallback(async () => {
    setRetrying(true);
    try {
      const result = await ensureLegacyHtmlPreferencesMigrated();
      setNotice(result.notice);
      if (result.status === "migrated") onMigrated();
    } finally {
      setRetrying(false);
    }
  }, [onMigrated]);

  return { notice, retrying, retry };
}
