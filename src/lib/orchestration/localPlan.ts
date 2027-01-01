import type { OrchestrationSubscriptionSnapshot, OrchestrationTask } from "./ipc";
import { definition, languageActions, references, rename } from "./languageJob";
import { build, canApproveJob, canPlanJob, jobCapabilities, test } from "./workspaceJob";

import { projectBuild, projectTest } from "./workspaceProject";

export const followChapter = "browser.click";
export const documentOutline = "browser.snapshot";
export const debugStep = "dap.start";
export const debugSeries = "dap.debugSteps";
export const headerNavigation = "lsp.headerNavigation";
export const headerDiscovery = "lsp.headerDiscovery";
export const headerRename = "lsp.publicRename";
export const renameDiscovery = "lsp.renameDiscovery";
export const chat = "llm.chat";
export const publicDirectory = "session.read_public_directory";
export const publicProfiles = "session.read_public_profiles";
export const publicProfile = "session.read_public_profile";
export const publicWordTable = "viewer.read_public_docx_table";
export const selectedDirectory = "fs.list_selected";
export const includeGraph = "workspace.include_graph";
export const publicArchive = "archive.list_public";
export const workbookDifferences = "viewer.compare_public_xlsx";
export const publicCells = "viewer.read_public_xlsx";
export const noteRead = "notes.read";
export const noteSearch = "notes.search";
export type NoteAction = typeof noteRead | typeof noteSearch;
export const localActions = [build, test, projectBuild, projectTest, ...languageActions, debugStep, noteSearch, noteRead, chat, documentOutline, followChapter,
  publicCells, selectedDirectory, includeGraph, publicArchive, publicWordTable, workbookDifferences, publicProfile, publicProfiles, publicDirectory] as const;
export type LocalAction = typeof localActions[number];

export const localTitles = {
  [debugStep]: "orchestration.debugTitle",
  [publicProfile]: "orchestration.publicProfileTitle",
  [publicDirectory]: "orchestration.sessionDirectoryTitle",
  [publicProfiles]: "orchestration.publicProfilesTitle",
  [publicWordTable]: "orchestration.workerWordTitle",
  [selectedDirectory]: "orchestration.selectedListTitle",
  [includeGraph]: "orchestration.includeGraphTitle",
  [publicArchive]: "orchestration.archiveTitle",
  [workbookDifferences]: "orchestration.diffBookTitle",
  [publicCells]: "orchestration.publicCellsTitle",
  [followChapter]: "orchestration.webFollow",
  [documentOutline]: "orchestration.webOutline",
  [chat]: "orchestration.offlineChat",
  [definition]: "orchestration.languageDefinition",
  [references]: "orchestration.languageReferences",
  [rename]: "orchestration.languageRename",
  [projectBuild]: "orchestration.projectBuild",
  [projectTest]: "orchestration.projectTest",
  [build]: "orchestration.jobBuild",
  [test]: "orchestration.jobTest",
  [noteRead]: "orchestration.notesRead",
  [noteSearch]: "orchestration.notesSearch",
} as const;
export const localApprovals = {
  [debugStep]: "orchestration.debugApproval",
  [publicProfile]: "orchestration.publicProfilePlanApprove",
  [publicDirectory]: "orchestration.sessionDirectoryPlanApprove",
  [publicProfiles]: "orchestration.publicProfilesPlanApprove",
  [publicWordTable]: "orchestration.workerWordPlanApprove",
  [selectedDirectory]: "orchestration.selectedListApprove",
  [includeGraph]: "orchestration.includeGraphPlanApprove",
  [publicArchive]: "orchestration.archivePlanApprove",
  [workbookDifferences]: "orchestration.diffBookPlanApprove",
  [publicCells]: "orchestration.publicCellsPlanApprove",
  [followChapter]: "orchestration.webLinkApprove",
  [documentOutline]: "orchestration.webApprove",
  [chat]: "orchestration.offlineApprove",
  [definition]: "orchestration.languageApproveDefinition",
  [references]: "orchestration.languageApproveReferences",
  [rename]: "orchestration.languageApproveRename",
  [projectBuild]: "orchestration.projectApproveBuild",
  [projectTest]: "orchestration.projectApproveTest",
  [build]: "orchestration.jobApproveBuild",
  [test]: "orchestration.jobApproveTest",
  [noteRead]: "orchestration.notesApproveRead",
  [noteSearch]: "orchestration.notesApproveSearch",
} as const;

export function isNote(scope: unknown): scope is NoteAction {
  return scope === noteSearch || scope === noteRead;
}

export function localAction(scope?: string[]) {
  return localActions.find((item) => scope?.includes(item));
}

export function localCapabilities(
  raw: string[], label: string | undefined, settings: OrchestrationSubscriptionSnapshot["settings"],
) {
  const list = jobCapabilities(raw.filter((item) => item !== debugStep && item !== debugSeries && !isNote(item) && item !== "personal.mail"
    && item !== followChapter && item !== documentOutline && item !== chat && item !== "personal.draft"
    && item !== includeGraph && item !== selectedDirectory && item !== publicArchive && item !== publicWordTable && item !== publicCells && item !== workbookDifferences && item !== publicProfile && item !== publicProfiles
    && item !== publicDirectory && item !== "viewer.ownerWorkbook"
    && item !== "viewer.ownerWordTable"
    && item !== "viewer.ownerCsvRange"
    && item !== "fs.ownerFilePair"
    && item !== "voice.ownerTranscribe" && item !== "lsp.publicHeader" && item !== "lsp.publicHeaders" && item !== headerNavigation
    && item !== headerDiscovery && item !== headerRename && item !== renameDiscovery
    && item !== "personal.calendar" && item !== "wsl.list" && item !== "serial.list"
    && item !== "nettools.interface_summary" && item !== "ocr.recognize"
    && item !== "capture.screenshot"), label, settings.workspaceActions);
  if (label === "main" && settings.publicHeader === true && (list.includes(definition) || list.includes(references))) {
    list.push("lsp.publicHeader");
  }
  if (label === "main" && settings.debugCStep === true) {
    list.push(debugStep);
    if (settings.debugCSteps === true) list.push(debugSeries);
  }
  if (label === "main" && settings.publicHeaders === true && (list.includes(definition) || list.includes(references))) {
    list.push("lsp.publicHeaders");
  }
  if (label === "main" && settings.publicRename === true && list.includes(rename)) list.push(headerRename);
  if (label === "main" && settings.renameDiscovery === true && list.includes(headerRename)) list.push(renameDiscovery);
  if (label === "main" && settings.headerNavigation === true
    && (list.includes("lsp.publicHeaders") || list.includes("lsp.publicHeader"))) list.push(headerNavigation);
  if (label === "main" && settings.headerDiscovery === true
    && list.includes("lsp.publicHeaders") && list.includes("lsp.publicHeader")) list.push(headerDiscovery);
  if (label === "main" && settings.ownerWorkbook === true) list.push("viewer.ownerWorkbook");
  if (label === "main" && settings.ownerWordTable === true) list.push("viewer.ownerWordTable");
  if (label === "main" && settings.ownerCsvRange === true) list.push("viewer.ownerCsvRange");
  if (label === "main" && settings.ownerFilePair === true) list.push("fs.ownerFilePair");
  if (label === "main" && settings.personalVoice === true) list.push("voice.ownerTranscribe");
  if (label === "main" && settings.personalOcr === true) {
    list.push("ocr.recognize");
    if (settings.personalRegion === true) list.push("capture.screenshot");
  }
  if (label === "main" && settings.wslInventory === true) list.push("wsl.list");
  if (label === "main" && settings.serialInventory === true) list.push("serial.list");
  if (label === "main" && settings.interfaceSummary === true) list.push("nettools.interface_summary");
  if (label === "main" && settings.personalMail === true) {
    list.push("personal.mail");
    if (settings.personalDraft === true) list.push("personal.draft");
    if (settings.personalCalendar === true) list.push("personal.calendar");
  }
  if (label === "main" && settings.publicLinks === true) list.push(followChapter);
  if (label === "main" && settings.publicDocuments === true) list.push(documentOutline);
  if (label === "main" && settings.localChat === true) list.push(chat);
  if (label === "main" && settings.publicDirectory === true) list.push(publicDirectory);
  if (label === "main" && settings.publicProfiles === true) list.push(publicProfiles);
  if (label === "main" && settings.publicProfile === true) list.push(publicProfile);
  if (label === "main" && settings.publicWordTable === true) list.push(publicWordTable);
  if (label === "main" && settings.selectedDirectory === true) list.push(selectedDirectory);
  if (label === "main" && settings.includeGraph === true) list.push(includeGraph);
  if (label === "main" && settings.publicArchive === true) list.push(publicArchive);
  if (label === "main" && settings.workbookDifferences === true) list.push(workbookDifferences);
  if (label === "main" && settings.publicWorkbook === true) list.push(publicCells);
  if (label === "main" && settings.publicNotes === true) list.push(noteSearch, noteRead);
  return list;
}

export function canPlanNotes(agent: string, capabilities: string[], action: NoteAction) {
  return isNote(action) && capabilities.includes(action) && capabilities.includes("run.plan")
    && ["Codex", "Claude Code", "ACP · Gemini", "acp-v2"].includes(agent);
}

export function canPlanLocal(agent: string, capabilities: string[], action: LocalAction) {
  if (action === debugStep || action === publicProfile || action === publicProfiles || action === publicDirectory
    || action === includeGraph || action === selectedDirectory || action === publicArchive || action === publicWordTable
    || action === workbookDifferences || action === publicCells || action === chat || action === documentOutline || action === followChapter) return capabilities.includes("run.plan") && capabilities.includes(action)
    && ["Codex", "Claude Code", "ACP · Gemini", "acp-v2"].includes(agent);
  return isNote(action) ? canPlanNotes(agent, capabilities, action) : canPlanJob(agent, capabilities, action);
}

export function canApproveLocal(task: OrchestrationTask, capabilities: string[], action: LocalAction) {
  if (action !== debugStep && action !== publicProfile && action !== publicProfiles && action !== publicDirectory
    && action !== includeGraph && action !== selectedDirectory && action !== publicArchive && action !== publicWordTable
    && action !== workbookDifferences && action !== publicCells && action !== followChapter && action !== documentOutline && action !== chat && !isNote(action)) return canApproveJob(task, capabilities, action);
  return !task.parentTaskId && canPlanLocal(task.agentId, capabilities, action)
    && task.requestedScope?.length === 2 && task.requestedScope.includes(action)
    && task.requestedScope.includes("worktree:read");
}
