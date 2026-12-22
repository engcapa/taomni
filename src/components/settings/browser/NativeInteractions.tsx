import {useT} from "../../../lib/i18n";
import type {BrowserSecurityReport} from "../../../lib/ipc/browserSecurity";

type State = "nativeUnknown" | "nativeManaged" | "hoverGtk" | "hoverWinOn" | "hoverWinOff"
 | "mediaGesture" | "mediaNoGesture" | "elementOn" | "elementOff" | "scriptOn" | "scriptOff"
 | "fileDeny" | "dropOn" | "dropOff" | "authGtk";
const keys = ["linkHint","pageMedia","pageFullscreen","pageDialogs","pageFiles","pageDrop","pageAuth"] as const;

export function NativeInteractions({report}:{report:BrowserSecurityReport}){
 const t=useT(), obs=report.observations;
 // OS name or a linked engine version alone cannot establish that native
 // delegates were installed on this generation's currently displayed view.
 const adapter=report.engine&&((obs.viewAdapter==="gtk"&&report.platform==="linux")
  ||(obs.viewAdapter==="wk"&&report.platform==="macos")||(obs.viewAdapter==="wv2"&&report.platform==="windows"))?obs.viewAdapter:null;
 const value=(v:boolean|null|undefined,yes:State,no:State):State=>v===true?yes:v===false?no:"nativeUnknown";
 const fallback:State=adapter?"nativeManaged":"nativeUnknown";
 const rows:Record<typeof keys[number],State>={
  linkHint:adapter==="gtk"?"hoverGtk":adapter==="wv2"?value(obs.nativeStatusBar,"hoverWinOn","hoverWinOff"):fallback,
  pageMedia:adapter==="gtk"||adapter==="wk"?value(obs.mediaRequiresGesture,"mediaGesture","mediaNoGesture"):fallback,
  pageFullscreen:adapter==="gtk"||adapter==="wk"?value(obs.elementFullscreen,"elementOn","elementOff"):fallback,
  pageDialogs:adapter==="wv2"?value(obs.nativeScriptDialogs,"scriptOn","scriptOff"):fallback,
  pageFiles:adapter==="gtk"||adapter==="wk"?"fileDeny":fallback,
  pageDrop:adapter==="wv2"?value(obs.externalDrop,"dropOn","dropOff"):fallback,
  pageAuth:adapter==="gtk"?"authGtk":fallback,
 };
 return <details data-testid="browser-native-interactions" data-adapter={adapter??"unknown"}>
  <summary data-testid="browser-native-controls-toggle">{t("browserSettings.security.interactions")}</summary>
  <dl className="grid min-w-0 grid-cols-[minmax(6rem,1fr)_minmax(0,2fr)] gap-2">
   {keys.map(k=><div className="contents" key={k}><dt>{t(`browserSettings.security.${k}`)}</dt>
    <dd data-testid="browser-native-control" data-control={k} data-state={rows[k]}>{t(`browserSettings.security.${rows[k]}`)}</dd></div>)}
  </dl><p className="text-ui-small">{t("browserSettings.security.interactionNote")}</p>
 </details>;
}
