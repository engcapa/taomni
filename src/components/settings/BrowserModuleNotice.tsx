import { useEffect, useId, useRef } from "react";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";

interface Props {
  requested: string | null;
  manage: () => void;
  dismiss: () => void;
}

/** The removed panel has no active settings, web content or install authority. */
export function BrowserModuleNotice({ requested, manage, dismiss }: Props) {
  const t = useT();
  const message = useId();
  const control = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (requested) control.current?.focus({ preventScroll: true });
  }, [requested]);
  return (
    <div data-testid="settings-browser-unavailable"
      className="mt-2 flex flex-wrap items-center gap-2 rounded border border-[var(--taomni-divider)] p-2 text-ui-body">
      <p role="status" id={message} className="min-w-0 flex-1 basis-56">{t("webLinks.settingsUnavailable")}</p>
      <Button ref={control} data-testid="settings-browser-manage" aria-describedby={message} onClick={manage}>
        {t("webLinks.manage")}
      </Button>
      <Button variant="ghost" data-testid="settings-browser-dismiss" onClick={dismiss}>
        {t("webLinks.dismissSettingsNotice")}
      </Button>
    </div>
  );
}
