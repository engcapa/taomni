import {useEffect,useState} from "react";
import {browserDownloadDisplay} from "../../lib/ipc/browserIdentity";
import {useBrowserStore} from "../../stores/browserStore";
/** A presentation preference, not a permission: never hides warnings, errors, offers or active work. */
export function useDownloadDisplay(){
 const lease=useBrowserStore(s=>s.leaseId),epoch=useBrowserStore(s=>s.epoch);
 const [show,setShow]=useState(true),[error,setError]=useState(false);
 useEffect(()=>{let live=true;setShow(true);setError(false);const read=()=>{if(lease)void browserDownloadDisplay(lease,epoch).then(v=>{if(live)setShow(v)}).catch(()=>{if(live)setError(true)})};read();window.addEventListener("taomni:browser-download-display",read);return()=>{live=false;window.removeEventListener("taomni:browser-download-display",read)}},[lease,epoch]);
 const change=async(v:boolean)=>{if(!lease)return;try{const enabled=await browserDownloadDisplay(lease,epoch,v);if(useBrowserStore.getState().leaseId===lease){setShow(enabled);setError(false)}}catch{if(useBrowserStore.getState().leaseId===lease)setError(true)}};
 return {show,error,change,enabled:!!lease}
}
