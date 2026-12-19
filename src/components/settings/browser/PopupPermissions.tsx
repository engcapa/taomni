import { useEffect, useState } from "react";
import { PanelsTopLeft } from "lucide-react";
import { useT } from "../../../lib/i18n";
import { browserPopupPermissions } from "../../../lib/ipc/browser";
import { Button } from "../../ui/Button";
import { BrowserSettingsSection } from "./BrowserSettingsSection";

export function PopupPermissions() {
  const t = useT();
  const [sites, setSites] = useState<string[]>([]);
  const [removing, setRemoving] = useState<string>();
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let active = true;
    void browserPopupPermissions().then((list) => {
      if (active) setSites(list ?? []);
    }).catch(() => { if (active) setFailed(true); });
    return () => { active = false; };
  }, []);

  async function remove(site: string) {
    if (removing) return;
    setRemoving(site);
    setFailed(false);
    try {
      setSites(await browserPopupPermissions(site));
    } catch {
      setFailed(true);
    } finally {
      setRemoving(undefined);
    }
  }

  if (!sites.length && !failed) return null;
  return (
    <BrowserSettingsSection id="popups" title={t("browser.popupSites")}
      description={t("browser.popupDescription")} icon={<PanelsTopLeft size={14} />}>
      {sites.map((site) => (
        <div key={site} className="mt-2 flex items-center justify-between gap-2">
          <bdi className="break-all">{site}</bdi>
          <Button busy={removing === site} disabled={!!removing} data-testid="browser-popup-remove"
            aria-label={t("browser.popupRemove") + " " + site} onClick={() => void remove(site)}>
            {t("browser.popupRemove")}
          </Button>
        </div>
      ))}
      {failed && <p role="alert">{t("browser.noticeActionFailed")}</p>}
    </BrowserSettingsSection>
  );
}
