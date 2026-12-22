import {useLayoutEffect,useRef,useState,type RefObject} from "react";
import {House,BriefcaseBusiness,UserRound} from "lucide-react";
import type {IdentitySummary} from "../../lib/ipc/browserIdentity";
import {useT} from "../../lib/i18n";

/** Never show a misleading partial identity. Measure in the toolbar's actual
 * typeface (including scale changes), not by viewport width or character count. */
export function nameFits(width:number,labelWidth:number):boolean{
  return width===0 || (width>=660 && labelWidth+34<=Math.min(236,width*.24));
}
export function BrowserIdentityChip({entry,width,button,open,activate}:{entry?:IdentitySummary;width:number;button:RefObject<HTMLButtonElement|null>;open:boolean;activate:()=>void}){
  const t=useT(),name=entry?.name??t("browser.identityUnavailable");
  const sample=useRef<HTMLSpanElement>(null),[labelWidth,setLabelWidth]=useState(0);
  useLayoutEffect(()=>{const el=sample.current;if(!el)return;
    const read=()=>setLabelWidth(el.getBoundingClientRect().width);read();
    if(typeof ResizeObserver==="undefined")return;
    const o=new ResizeObserver(read);o.observe(el);return()=>o.disconnect();
  },[name]);
  const iconOnly=!nameFits(width,labelWidth);
  const Icon=entry?.avatarRef==="work"?BriefcaseBusiness:entry?.avatarRef==="home"?House:UserRound;
  const aria=t("browser.identities")+": "+name;
  return <button ref={button} type="button" className="browser-identity-chip browser-identity-trigger" data-testid="browser-identity" data-compact={String(iconOnly)} data-color={entry?.color??""} aria-haspopup="dialog" aria-expanded={open} aria-label={aria} title={aria} disabled={!entry} onClick={activate}>
    <Icon size={16} aria-hidden="true"/><span ref={sample} className="browser-identity-measure" aria-hidden="true">{name}</span>
    {!iconOnly&&<span className="browser-identity-label" data-testid="browser-identity-label">{name}</span>}
  </button>;
}
