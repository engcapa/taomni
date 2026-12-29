import { defaultBrowserPreferences, type BrowserPreferences } from "../../../lib/ipc/browser";

export interface BrowserPreferencesChanged {
  search: boolean;
  network: boolean;
  localHtml: boolean;
  /** Number of settings sections that differ from the shipped defaults. */
  sections: number;
}

type Proxy=BrowserPreferences["network"]["custom"];
function semantic(c:Proxy){return [c.enabled,c.mode,c.kind,c.host,c.port,Boolean(c.usernameChange??(c.hasUsername??c.username)),Boolean(c.passwordChange??(c.hasPassword??c.password_ref)),Boolean(c.sessionChange??(c.hasSession??c.session_id))]}
function sameValue(a:Proxy,b:Proxy){return JSON.stringify(semantic(a))===JSON.stringify(semantic(b))}
function resetProxy(current:Proxy,defaults:Proxy):Proxy{
 if(current.projectionVersion!==1)return defaults;
 if(sameValue(current,defaults))return current;
 if(!current.editId)throw new Error("proxy-editor-owner");
 return {...current,...defaults,usernameChange:"",passwordChange:"",sessionChange:"",hasUsername:false,hasPassword:false,hasSession:false};
}
export function resetBrowserPreferences(current: BrowserPreferences): BrowserPreferences {
  const defaults = defaultBrowserPreferences();
  defaults.revision = current.revision;
  // The obsolete field is still part of this whole-row legacy write. Reset
  // must preserve the value Core can read until the first explicit choice.
  defaults.linkTarget = current.linkTarget;
  defaults.network.custom = resetProxy(current.network.custom, defaults.network.custom);
  defaults.localHtml.network.custom = resetProxy(current.localHtml.network.custom, defaults.localHtml.network.custom);
  return defaults;
}
/** Section-level "changed from default" markers (design §3.4). */
export function changedSections(preferences: BrowserPreferences): BrowserPreferencesChanged {
  const defaults = defaultBrowserPreferences();
  const search = preferences.searchTemplate !== defaults.searchTemplate;
  const network = preferences.network.mode !== defaults.network.mode
    || !sameValue(preferences.network.custom, defaults.network.custom);
  const localHtml = preferences.localHtml.scripts !== defaults.localHtml.scripts
    || preferences.localHtml.networkPolicy !== defaults.localHtml.networkPolicy
    || preferences.localHtml.network.mode !== defaults.localHtml.network.mode
    || !sameValue(preferences.localHtml.network.custom, defaults.localHtml.network.custom);
  const sections = [search, network, localHtml].filter(Boolean).length;
  return { search, network, localHtml, sections };
}

export const DEFAULT_BROWSER_PREFERENCES = defaultBrowserPreferences();
