import { canPlanInspection, inspectionAgent, inspectionPath, validInspectionBase } from "./localInspectionPlan";
import { deepSeekAgent, safeDeepSeekText } from "./deepSeekReview";
import { geminiAgent, safeGeminiText } from "./geminiReview";
import { canPlanLocal, debugStep, chat, includeGraph, selectedDirectory, publicArchive, publicWordTable, workbookDifferences, publicCells, publicProfile, publicProfiles, publicDirectory, documentOutline, followChapter, canPlanNotes, type NoteAction } from "./localPlan";
import { canPlanJob, type WorkspaceAction } from "./workspaceJob";
import { canPlanDatabase, remoteSessionAction, databaseAction, pgStatsAction, pgForeignKeyAction, pgIndexesAction, mariaAction, panweiAction, clickhouseAction, starrocksAction, trinoAction, prestoAction, sqlserverAction, oracleAction, mysqlAction, mysqlIndexesAction, redisKeysAction, redisFlagAction, redisCountersAction, redisHashAction, redisSetAction, redisScoresAction, hbaseAction, hbaseFlagsAction } from "./databaseSession";
import { canDelegate, validDelegateBudget, type DelegateBudget } from "./delegatePlan";
import { canPlanPeer, workspaceAvailable, type AcpPeer } from "./acpPeer";
import { canReviewModel } from "./modelReview";
import { isPassiveAgentLabel } from "./agentCatalog";
import { readPtyPresets, validPrompt, type PtyPreset } from "./ptyReview";

export interface RunPlan {
  continuationOf?: { runId: string; createdAtMs: number; generation: string };
  objective: string;
  projectId: string;
  baseRef: string;
  leadAgent: string;
  acpPeerRef?: string;
  ptyPeerRef?: string;
  delegateBudget?: DelegateBudget;
  allowWrite?: boolean;
  workspaceAction?: WorkspaceAction | typeof debugStep | typeof publicDirectory | typeof publicProfiles | typeof publicProfile | typeof includeGraph | typeof selectedDirectory | typeof publicArchive | typeof publicWordTable
    | typeof workbookDifferences | typeof publicCells | typeof chat | typeof documentOutline | typeof followChapter;
  noteAction?: NoteAction;
  remoteCheck?: "tunnel.read_health" | "terminal.run" | "ssh.verify_tree" | "sftp.verify_file" | "sftp.read_public_text" | "sftp.read_release" | "storage.object_size" | "storage.verify_object" | "storage.list_prefix" | "storage.read_fields" | "storage.read_paths";
  requestPostgres?: boolean;
  requestPostgresForeignKey?: boolean;
  requestPostgresStats?: boolean;
  indexAction?: typeof pgIndexesAction | typeof mysqlIndexesAction;
  requestMysql?: boolean;
  requestMariadb?: boolean;
  requestPanwei?: boolean;
  requestClickhouse?: boolean;
  requestStarrocks?: boolean;
  requestTrino?: boolean;
  requestPresto?: boolean;
  requestSqlserver?: boolean;
  requestOracle?: boolean;
  requestHbaseFlag?: boolean;
  requestHbaseFlags?: boolean;
  redisProjection?: "keys" | "boolean" | "counters" | "hashFlags" | "setMembers" | "publicScores";
  requestRedisVersion?: boolean;
  requestSqliteDescription?: boolean;
  requestDocxRead?: boolean;
  requestFileStat?: boolean;
  requestDirectory?: boolean;
  requestBranches?: boolean;
  requestDocumentEdit?: boolean;
  requestModel?: boolean;
}

interface Context {
  capabilities: string[];
  windowLabel: string;
  acpV2Peer: AcpPeer | null;
  ptyPresets: PtyPreset[];
}

export function planScope(input: RunPlan, context: Context): string[] | null {
  const { leadAgent, acpPeerRef, ptyPeerRef, allowWrite, requestModel } = input;
  if (isPassiveAgentLabel(leadAgent)) return null;
  if (leadAgent.trim().toLowerCase() === deepSeekAgent.toLowerCase()
    && (leadAgent !== deepSeekAgent || !requestModel || input.continuationOf
      || !safeDeepSeekText(input.objective.trim(), 16384))) return null;
  const { windowLabel, capabilities, ptyPresets, acpV2Peer } = context;
  const atomic = capabilities.includes("run.plan");
  if (!canPlanPeer(leadAgent, acpPeerRef, atomic, windowLabel, acpV2Peer)
    || (acpPeerRef && !workspaceAvailable(acpV2Peer, capabilities))) return null;
  const optional = [
    input.requestRedisVersion && "redis.info_readonly",
    input.requestSqliteDescription && "db.describe_table",
    input.requestDocxRead && "viewer.read_docx",
    input.requestDocumentEdit && "document.edit",
    input.requestFileStat && "fs.stat",
    input.requestDirectory && "fs.list",
    input.requestBranches && "git.list_branches",
  ].filter((s): s is string => typeof s === "string");
  const requested = ["worktree:read"];
  const main = atomic && windowLabel === "main";
  const database = input.requestHbaseFlag !== undefined || input.requestPostgres || input.requestMysql || input.redisProjection !== undefined
    || input.indexAction !== undefined || input.requestPostgresForeignKey !== undefined || input.requestPostgresStats !== undefined
    || input.requestMariadb !== undefined || input.requestPanwei !== undefined || input.requestClickhouse !== undefined
    || input.requestStarrocks !== undefined
    || input.requestTrino !== undefined
    || input.requestPresto !== undefined
    || input.requestSqlserver !== undefined
    || input.requestOracle !== undefined
    || input.requestHbaseFlags !== undefined;
  const label = leadAgent.trim().normalize("NFKC").toLowerCase();
  if (label === "builtin-llm" || label === inspectionAgent.toLowerCase()) {
    if (leadAgent !== inspectionAgent || !canPlanInspection(windowLabel, capabilities)
      || inspectionPath(input.projectId) || !validInspectionBase(input.baseRef)
      || allowWrite || optional.length || ptyPeerRef !== undefined || requestModel || database
      || input.workspaceAction !== undefined || input.remoteCheck !== undefined || input.noteAction !== undefined
      || input.delegateBudget !== undefined) return null;
    return requested;
  }
  if (input.requestBranches && (!main || !capabilities.includes("git.list_branches") || optional.length !== 1
    || allowWrite || input.continuationOf || !input.projectId.trim().startsWith("/")
    || (leadAgent !== "Claude Code" && leadAgent !== "Codex"))) return null;
  if (acpPeerRef && acpV2Peer?.isolation) {
    if (!main || leadAgent !== "acp-v2" || allowWrite || optional.length || ptyPeerRef !== undefined
      || requestModel || input.workspaceAction !== undefined || input.remoteCheck !== undefined || input.noteAction !== undefined
      || database
      || input.delegateBudget !== undefined) return null;
    return requested;
  }
  if (input.noteAction !== undefined) {
    if (!main || input.continuationOf || ptyPeerRef !== undefined || input.delegateBudget || allowWrite
      || input.workspaceAction !== undefined || input.remoteCheck !== undefined || requestModel || optional.length
      || database
      || !canPlanNotes(leadAgent, capabilities, input.noteAction)) return null;
    return [...requested, input.noteAction];
  }
  if (input.remoteCheck !== undefined) {
    if (!main || input.continuationOf || ptyPeerRef !== undefined || input.delegateBudget || allowWrite
      || database || requestModel
      || input.workspaceAction !== undefined || optional.length
      || !remoteSessionAction(input.remoteCheck)
      || !canPlanDatabase(leadAgent, capabilities, input.remoteCheck)) return null;
    return [...requested, input.remoteCheck];
  }
  if (input.workspaceAction !== undefined) {
    if (!main || input.continuationOf || ptyPeerRef !== undefined || input.delegateBudget || allowWrite
      || database || requestModel
      || optional.length || !(input.workspaceAction === debugStep || input.workspaceAction === includeGraph || input.workspaceAction === selectedDirectory || input.workspaceAction === publicArchive || input.workspaceAction === publicWordTable
        || input.workspaceAction === workbookDifferences || input.workspaceAction === publicCells || input.workspaceAction === chat || input.workspaceAction === documentOutline
        || input.workspaceAction === followChapter || input.workspaceAction === publicProfile || input.workspaceAction === publicProfiles
        || input.workspaceAction === publicDirectory
        ? canPlanLocal(leadAgent, capabilities, input.workspaceAction)
        : canPlanJob(leadAgent, capabilities, input.workspaceAction))) return null;
    return [...requested, input.workspaceAction];
  }
  if (database) {
    if (input.indexAction !== undefined && input.indexAction !== pgIndexesAction && input.indexAction !== mysqlIndexesAction) return null;
    if (input.redisProjection !== undefined && !["keys", "boolean", "counters", "hashFlags", "setMembers", "publicScores"].includes(input.redisProjection)) return null;
    if (input.requestHbaseFlag !== undefined && input.requestHbaseFlag !== true) return null;
    if (input.requestPostgresForeignKey !== undefined && input.requestPostgresForeignKey !== true) return null;
    if (input.requestPostgresStats !== undefined && input.requestPostgresStats !== true) return null;
    if (input.requestMariadb !== undefined && input.requestMariadb !== true) return null;
    if (input.requestPanwei !== undefined && input.requestPanwei !== true) return null;
    if (input.requestClickhouse !== undefined && input.requestClickhouse !== true) return null;
    if (input.requestStarrocks !== undefined && input.requestStarrocks !== true) return null;
    if (input.requestTrino !== undefined && input.requestTrino !== true) return null;
    if (input.requestPresto !== undefined && input.requestPresto !== true) return null;
    if (input.requestSqlserver !== undefined && input.requestSqlserver !== true) return null;
    if (input.requestOracle !== undefined && input.requestOracle !== true) return null;
    if (input.requestHbaseFlags !== undefined && input.requestHbaseFlags !== true) return null;
    const action = input.requestHbaseFlags ? hbaseFlagsAction
      : input.requestOracle ? oracleAction
      : input.requestSqlserver ? sqlserverAction
      : input.requestPresto ? prestoAction
      : input.requestTrino ? trinoAction
      : input.requestStarrocks ? starrocksAction
      : input.requestClickhouse ? clickhouseAction
      : input.requestPanwei ? panweiAction
      : input.requestMariadb ? mariaAction
      : input.requestPostgresStats ? pgStatsAction
      : input.requestPostgresForeignKey ? pgForeignKeyAction : input.requestHbaseFlag ? hbaseAction : input.redisProjection === "keys" ? redisKeysAction : input.redisProjection === "boolean"
      ? redisFlagAction : input.redisProjection === "counters" ? redisCountersAction
      : input.redisProjection === "setMembers" ? redisSetAction
      : input.redisProjection === "publicScores" ? redisScoresAction
      : input.redisProjection === "hashFlags" ? redisHashAction : input.indexAction ?? (input.requestMysql ? mysqlAction : databaseAction);
    if ([input.requestMysql, input.requestMariadb, input.requestPanwei, input.requestClickhouse, input.requestStarrocks, input.requestTrino, input.requestPresto, input.requestSqlserver, input.requestOracle, input.requestPostgres, input.requestPostgresStats, input.requestPostgresForeignKey, input.requestHbaseFlag, input.requestHbaseFlags, input.redisProjection, input.indexAction].filter(Boolean).length !== 1) return null;
    if (!main || input.continuationOf || ptyPeerRef !== undefined || input.delegateBudget || allowWrite
      || requestModel || optional.length || !canPlanDatabase(leadAgent, capabilities, action)) return null;
    return [...requested, action];
  }
  if (input.delegateBudget !== undefined) {
    if (!main || input.continuationOf || ptyPeerRef !== undefined || allowWrite || requestModel || optional.length
      || !canDelegate(leadAgent, capabilities) || !validDelegateBudget(input.delegateBudget)) return null;
    if (input.delegateBudget.childStatus && !capabilities.includes("delegate.status")) return null;
    return [...requested, "delegate.task", ...(input.delegateBudget.childStatus ? ["delegate.status"] : [])];
  }
  if (leadAgent.trim().toLowerCase().startsWith("pty:") || ptyPeerRef !== undefined) {
    if (!main || allowWrite || requestModel || optional.length || input.continuationOf
      || !validPrompt(input.objective) || !readPtyPresets(ptyPresets).some((p) =>
        "pty:" + p.id === leadAgent && p.peerRef === ptyPeerRef)) return null;
    return [...requested, "pty.review"];
  }
  if (requestModel) {
    if (leadAgent === geminiAgent && (input.continuationOf || !safeGeminiText(input.objective.trim(), 16384))) return null;
    if (!main || !canReviewModel(leadAgent, capabilities) || allowWrite || optional.length) return null;
    return [...requested, "model.request"];
  }
  if (allowWrite) requested.push("worktree:write");
  if (optional.length && (!main || !capabilities.includes("run.tools")
    || (input.requestDirectory && !capabilities.includes("fs.list"))
    || (input.requestDocumentEdit && !capabilities.includes("document.proposals")))) return null;
  return [...requested, ...optional];
}
