import { useT } from "../../lib/i18n";
import type { IdentityCopySelection } from "../../lib/ipc/browserIdentity";

// The old wire shape still requires this field. No identity may opt into
// copying a document preference now owned by the application profile.
export const noCopy: IdentityCopySelection = {
  search: false, proxy: false, bookmarks: false, downloads: false, html: false,
};
const categories = ["search", "proxy", "bookmarks", "downloads"] as const;

interface IdentityCopyOptionsProps {
  value: IdentityCopySelection;
  onChange: (value: IdentityCopySelection) => void;
  disabled: boolean;
}

export function IdentityCopyOptions({ value, onChange, disabled }: IdentityCopyOptionsProps) {
  const t = useT();
  return (
    <fieldset disabled={disabled} data-testid="browser-copy-options">
      <legend>{t("browser.identityCopyTitle")}</legend>
      {categories.map(key => (
        <label key={key}>
          <input type="checkbox" data-testid="browser-copy-category" data-category={key}
            checked={value[key]} onChange={event => onChange({ ...value, html: false, [key]: event.target.checked })} />
          {t(`browser.identityCopy_${key}`)}
        </label>
      ))}
      <p>{t("browser.identityCopyNotice")}</p>
    </fieldset>
  );
}
