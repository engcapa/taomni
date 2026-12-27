import {invoke} from "@tauri-apps/api/core";
import type {CapabilityLimitation} from "./browser";
export interface SecurityObservations {
  viewAdapter?:"gtk"|"wk"|"wv2"|null;
  mediaRequiresGesture?:boolean|null; elementFullscreen?:boolean|null;
  nativeStatusBar?:boolean|null; nativeScriptDialogs?:boolean|null; externalDrop?:boolean|null;
  processSandbox?:boolean|null;trackingPrevention?:boolean|null;thirdPartyCookies?:"allow"|"block-all"|"block-third-party"|null;reputationRequested?:boolean|null;webRtcDisabled?:boolean|null}
export interface BrowserSecurityReport {routeState?:"ready"|"pending"|"blocked"|"unknown";routeMode?:"app"|"custom"|"none"|null;platform:string;engine:string|null;engineVersion:string|null;observations:SecurityObservations;safeBrowsing:"system-unverified"|"requested"|"off";systemPermissions:"system-managed";isolated:boolean|null;routes:string[];downloadKinds:string[];limitations:CapabilityLimitation[]}
export interface BrowserSettingsScope {identity:string;generation:string;showCompleted:boolean;security:BrowserSecurityReport}
export const browserSettingsScope=(observed?:BrowserSettingsScope,showCompleted?:boolean)=>invoke<BrowserSettingsScope>("browser_settings_scope",observed&&typeof showCompleted==="boolean"?{change:{identity:observed.identity,generation:observed.generation,expected:observed.showCompleted,showCompleted}}:{});

export interface FailedSubject {leaseId:string; epoch:number; tabId:string; navId:number}
export const openFailedSystem=(subject:FailedSubject)=>invoke<void>("browser_open_failed_system",{subject});

export const reviewLinuxSandbox=(subject:FailedSubject,language:string)=>invoke<boolean>("browser_review_linux_sandbox",{subject,language});

/** Platform strings may be projected by a preview. Only a matching physical
 * adapter sample may describe an installed native policy. */
export function observedAdapter(report:BrowserSecurityReport):SecurityObservations["viewAdapter"] {
  const a=report.observations.viewAdapter;
  if(!report.engine)return null;
  return (a==="gtk"&&report.platform==="linux")||(a==="wv2"&&report.platform==="windows")
    ||(a==="wk"&&report.platform==="macos")?a:null;
}
