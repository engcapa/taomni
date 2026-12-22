import type { IdentityDirectorySnapshot, RouteSelector } from "../ipc/browserIdentity";
import { validateWebUrl } from "./url";
const error=(reason:string)=>Object.assign(new Error(reason),{code:"POLICY_DENIED",detailId:reason,retryable:false});
function authority(raw:string):[string, number|undefined] {
  const s=raw.trim();
  if(!s||s.length>300||/[\s\u0000-\u001f\u007f\/@?#\\%*]/u.test(s))throw error("identity-route-invalid");
  const split=s.startsWith("[")?s.indexOf("]")+1:s.indexOf(":");
  if(s.startsWith("[")&&!split)throw error("identity-route-invalid");
  const name=split<0?s:s.slice(0,split);
  const tail=split<0?"":s.slice(split);
  if(tail&&(!/^:\d+$/.test(tail)||Number(tail.slice(1))<1||Number(tail.slice(1))>65535))throw error("identity-route-invalid");
  let host:string;
  try{host=new URL("https://"+name+"/").hostname.replace(/\.+$/,"").toLowerCase();}catch{throw error("identity-route-invalid")}
  if(!host)throw error("identity-route-invalid");
  return [host,tail?Number(tail.slice(1)):undefined];
}
export function normalizeRoute(selector:RouteSelector):RouteSelector{
  if(selector.kind==="module"){if(!/^taomni-plugin-[a-z0-9]+(?:-[a-z0-9]+)*$/.test(selector.moduleId)||selector.moduleId.length>104)throw error("identity-route-invalid");return {...selector}}
  const [host,port]=authority(selector.kind==="exactHost"?selector.authority:selector.suffix);
  if(selector.kind==="exactHost")return {kind:"exactHost",authority:host+(port?`:${port}`:"")};
  if(port||host.startsWith("[")||/^\d+(\.\d+){3}$/.test(host)||!host.includes("."))throw error("identity-route-invalid");
  return {kind:"subdomain",suffix:host};
}
export function resolveIdentityRoute(directory:IdentityDirectorySnapshot,raw:string,moduleId?:string,explicit?:string):string{
  const checked=validateWebUrl(raw);if(!checked.ok)throw error("invalid-url");
  const u=new URL(checked.url.href), host=u.hostname.replace(/\.+$/,"").toLowerCase(), port=Number(u.port||(u.protocol==="https:"?443:80));
  let score=-1,chosen=directory.defaultId;
  for(const r of directory.rules??[]){const s=r.selector;let n=-1;
    if(s.kind==="exactHost"){const[h,p]=authority(s.authority);if(h===host&&(p==null||p===port))n=p?4000:3000;}
    else if(s.kind==="subdomain"&&host.endsWith("."+s.suffix))n=2000+s.suffix.length;
    else if(s.kind==="module"&&s.moduleId===moduleId)n=1000;
    if(n>score){score=n;chosen=r.identityId}
  }
  chosen=explicit??chosen;
  if(!directory.identities.some(i=>i.id===chosen&&i.state==="active"))throw error("identity-route-choose");
  return chosen;
}
