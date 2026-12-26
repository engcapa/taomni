import {useT} from "../../../lib/i18n";
import {observedAdapter,type BrowserSecurityReport} from "../../../lib/ipc/browserSecurity";

/** Describe the installed policy and its evidence boundary, not a connection
 * test. Opening this panel never makes a DNS, reputation or external request. */
export function NativeNetworkBoundaries({report}:{report:BrowserSecurityReport}){
 const t=useT(),adapter=observedAdapter(report);
 const facts={
  resourcesHeading:!adapter?"nativeUnknown":adapter==="wv2"?"resourcesWin":"resourcesWk",
  socketsHeading:adapter==="gtk"?"socketGate":adapter?"socketSystem":"nativeUnknown",
  dnsHeading:adapter?"dnsGate":"nativeUnknown",
  siteProcesses:adapter?"processGate":"nativeUnknown",
  rtcConsent:!adapter?"nativeUnknown":adapter==="gtk"&&report.observations.webRtcDisabled===true?"rtcGtkGate":"rtcOtherGate",
 };
 return <details data-testid="browser-network-coverage">
  <summary data-testid="browser-network-coverage-toggle">{t("browserSettings.security.networkFacts")}</summary>
  <dl className="grid min-w-0 grid-cols-[minmax(6rem,1fr)_minmax(0,2fr)] gap-2">{Object.entries(facts).map(([k,v])=>
   <div className="contents" key={k}><dt>{t(`browserSettings.security.${k}`)}</dt>
    <dd data-testid="browser-network-bound" data-kind={k} data-evidence={v}>{t(`browserSettings.security.${v}`)}</dd></div>)}</dl>
 </details>;
}
