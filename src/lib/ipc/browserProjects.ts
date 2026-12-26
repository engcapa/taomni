import {invoke} from "@tauri-apps/api/core";
export interface ProjectRow{id:string;path:string;since:number;remembered:boolean}
export interface ProjectSubject{leaseId:string;epoch:number;tabId:string;token:string}
export const projectList=()=>invoke<ProjectRow[]>("browser_project_list");
export const projectRevoke=(id:string)=>invoke<void>("browser_project_revoke",{id});
export const projectPick=(subject:ProjectSubject|null,remember:boolean)=>invoke<boolean>("browser_project_pick",{subject,remember,language:document.documentElement.lang?.toLowerCase().startsWith("zh")?"zh":"en"});

export const previewNetworkOrigin=(subject:ProjectSubject,origin:string|null)=>
  invoke<boolean>("browser_preview_network_origin",{subject,origin,language:document.documentElement.lang?.toLowerCase().startsWith("zh")?"zh":"en"});
