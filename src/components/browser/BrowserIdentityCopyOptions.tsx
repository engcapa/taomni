import { useT } from "../../lib/i18n";
import type {IdentityCopySelection} from "../../lib/ipc/browserIdentity";
export const noCopy:IdentityCopySelection={search:false,proxy:false,bookmarks:false,downloads:false,html:false};
const keys=["search","proxy","bookmarks","downloads","html"] as const;
export function IdentityCopyOptions({value,onChange,disabled}:{value:IdentityCopySelection;onChange:(v:IdentityCopySelection)=>void;disabled:boolean}){
  const t=useT();
  return <fieldset disabled={disabled} data-testid="browser-copy-options"><legend>{t("browser.identityCopyTitle")}</legend>
    {keys.map(k=><label key={k}><input type="checkbox" data-testid="browser-copy-category" data-category={k} checked={value[k]} onChange={e=>onChange({...value,[k]:e.target.checked})}/>{t(`browser.identityCopy_${k}` as "browser.identityCopy_search")}</label>)}
    <p>{t("browser.identityCopyNotice")}</p>
  </fieldset>
}
