import { remotePlanOwner } from "../../stores/remoteSessionOwner";
import { useObservedOwner } from "./useObservedOwner";
import { deepSeekAgent, safeDeepSeekText } from "../../lib/orchestration/deepSeekReview";
import { peerDescription, workspaceAvailable, workspacePeer } from "../../lib/orchestration/acpPeer";
import { canPlanLocal, debugSeries, debugStep, chat, includeGraph, selectedDirectory, publicArchive, publicWordTable, workbookDifferences, publicCells, publicProfile, publicProfiles, publicDirectory, documentOutline, followChapter, isNote, localTitles, localActions, type LocalAction } from "../../lib/orchestration/localPlan";
import {
  sshTreeAction, healthAction, canPlanDatabase, databaseAction, databaseActions, databaseOptions, mariaAction, panweiAction, clickhouseAction, starrocksAction, trinoAction, prestoAction, sqlserverAction, oracleAction, pgStatsAction, pgForeignKeyAction, pgIndexesAction, mysqlIndexesAction, mysqlAction, objectAction, sftpReleaseAction, sftpTextAction, objectFieldsAction, objectPathsAction, objectListAction, redisAction, remoteAction, remoteSessionAction,
  redisKeysAction, redisFlagAction, redisCountersAction, redisHashAction, redisSetAction, redisScoresAction, hbaseAction, hbaseFlagsAction, type DatabaseAction,
} from "../../lib/orchestration/databaseSession";
import { useDelegateDraft } from "./FleetDelegatePlan";
import { canDelegate } from "../../lib/orchestration/delegatePlan";
import type { RunPlan } from "../../lib/orchestration/runPlan";
import { ThemedSelect } from "../ThemedSelect";
import { usePtyOwner } from "./usePtyOwner";
import { usePtyProgramCheck } from "./usePtyProgramCheck";
import { validPrompt } from "../../lib/orchestration/ptyReview";
import { useVaultStore } from "../../stores/vaultStore";
import { geminiAgent, safeGeminiText } from "../../lib/orchestration/geminiReview";
import { canReviewModel } from "../../lib/orchestration/modelReview";
import { useCallback, useEffect, useState } from "react";
import { useOrchestrationStore, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { isProject } from "../../lib/orchestration/workspaceProject";
import { isLanguage } from "../../lib/orchestration/languageJob";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";
import { FleetAgentCapabilities } from "./FleetAgentCapabilities";
import { Modal } from "../ui/Modal";

interface FleetNewRunModalProps {
  restoredObjective?: string;
  onClose: () => void;
  onSubmit: (input: RunPlan) => Promise<boolean>;
}

const LEAD_AGENTS = ["Claude Code", "Codex", "ACP · Gemini", "Taomni Built-in"];

export function FleetNewRunModal({ onClose, onSubmit, restoredObjective }: FleetNewRunModalProps) {
  const t = useT();
  const [objective, setObjective] = useState(restoredObjective ?? "");
  const [projectId, setProjectId] = useState("");
  const [baseRef, setBaseRef] = useState("main");
  const [leadAgent, setLeadAgent] = useState(LEAD_AGENTS[0]);
  const [pinned, setPinned] = useState<string>();
  const vaultEpoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  const [jobDraft, setJobDraft] = useState<{ action: LocalAction; binding: string }>();
  const [dbDraft, setDbDraft] = useState<{ action: DatabaseAction; binding: string }>();
  const [write, setWrite] = useState(false);
  const [redis, setRedis] = useState(false);
  const [sqlite, setSqlite] = useState(false);
  const [docx, setDocx] = useState(false);
  const [documentEdit, setDocumentEdit] = useState(false);
  const [modelReview, setModelReview] = useState(false);
  const [fileStat, setFileStat] = useState(false);
  const [listSelection, setListSelection] = useState<string>();
  const [branchSelection, setBranchSelection] = useState<string>();
  const builtIn = leadAgent === "Taomni Built-in";
  const { connected, capabilities, error, generation, windowLabel, subscriptionId, acpV2Peer, ptyPresets } = useOrchestrationStore();
  const peer = windowLabel === "main" && !locked && connected && capabilities.includes("run.plan")
    && workspaceAvailable(acpV2Peer, capabilities) ? acpV2Peer : null;
  const unlocked = useVaultStore((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const presets = subscriptionId && unlocked && connected && restoredObjective === undefined && capabilities.includes("run.plan")
    && windowLabel === "main" ? ptyPresets : [];
  const deepSeek = leadAgent === deepSeekAgent;
  const offerDeepSeek = unlocked && connected && windowLabel === "main" && !!subscriptionId
    && restoredObjective === undefined && capabilities.includes("run.plan") && capabilities.includes("run.tools")
    && canReviewModel(deepSeekAgent, capabilities);
  const terminal = leadAgent.startsWith("pty:");
  const terminalOwner = usePtyOwner(terminal ? leadAgent : undefined, "program");
  const findPreset = (agent: string) => presets.find((p) => "pty:" + p.id === agent);
  const preset = findPreset(leadAgent);
  const selection = (agent: string) => {
    if (agent === deepSeekAgent) return offerDeepSeek ? JSON.stringify([generation, vaultEpoch, subscriptionId]) : undefined;
    const target = agent === "acp-v2" ? peer : findPreset(agent);
    return target ? JSON.stringify([generation, vaultEpoch, target, agent.startsWith("pty:") ? [subscriptionId, terminalOwner.revision] : null]) : undefined;
  };
  const binding = selection(leadAgent);
  const v2 = leadAgent === "acp-v2";
  const textOnly = v2 && !!peer?.isolation;
  const offlineLabel = workspacePeer(peer)
    ? "orchestration.acpWorkspaceReadOnly" : "orchestration.acpTextOnly";
  const stale = (terminal || v2 || deepSeek) && (!binding || pinned !== binding || (terminal && !terminalOwner.binding));
  useEffect(() => { if (stale) setPinned(undefined); }, [stale]);
  const [remoteUnconfirmed, setRemoteUnconfirmed] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const program = usePtyProgramCheck(stale ? undefined : preset, submitting, terminalOwner.current);
  const canRequestRedis = !deepSeek && !builtIn && !terminal && !textOnly && windowLabel === "main" && capabilities.includes("run.plan") && capabilities.includes("run.tools");
  const canList = canRequestRedis && capabilities.includes("fs.list");
  const directoryPlan = canList && !locked && connected ? JSON.stringify([generation, vaultEpoch, leadAgent]) : undefined;
  const directory = !!directoryPlan && listSelection === directoryPlan;
  useEffect(() => { if (!directoryPlan) setListSelection(undefined); }, [directoryPlan]);
  const canListBranches = canRequestRedis && capabilities.includes("git.list_branches")
    && restoredObjective === undefined && (leadAgent === "Claude Code" || leadAgent === "Codex");
  const branchPlan = canListBranches && !locked && connected && projectId.trim().startsWith("/") && baseRef.trim()
    ? JSON.stringify([generation, vaultEpoch, leadAgent, projectId.trim(), baseRef.trim()]) : undefined;
  const branches = !!branchPlan && branchSelection === branchPlan;
  useEffect(() => { if (!branches) setBranchSelection(undefined); }, [branches, branchPlan]);
  const canRequestModel = deepSeek ? offerDeepSeek && !stale : canRequestRedis
    && canReviewModel(leadAgent, capabilities) && (leadAgent !== geminiAgent || restoredObjective === undefined);
  const selectedModel = canRequestModel && modelReview;
  const gemini = selectedModel && leadAgent === geminiAgent;
  const invalidText = deepSeek ? !safeDeepSeekText(objective.trim(), 16384)
    : gemini && !safeGeminiText(objective.trim(), 16384);
  const dbBinding = JSON.stringify([generation, vaultEpoch, leadAgent, binding]);
  const remote = remoteSessionAction(dbDraft?.action) ? dbDraft?.action : undefined;
  const identifyPlan = useCallback((state: OrchestrationUiState, agent: string) =>
    remotePlanOwner(state, agent, remote), [remote]);
  const planOwner = useObservedOwner(leadAgent, identifyPlan);
  const sessionBinding = (action: DatabaseAction) => remoteSessionAction(action)
    ? JSON.stringify([dbBinding, subscriptionId, planOwner.binding]) : dbBinding;
  const canRequestDatabase = (action: DatabaseAction) => canRequestRedis && connected && !locked && !stale
    && (!remoteSessionAction(action) || !!planOwner.binding)
    && restoredObjective === undefined && canPlanDatabase(leadAgent, capabilities, action);
  const database = !!dbDraft && canRequestDatabase(dbDraft.action) && dbDraft.binding === sessionBinding(dbDraft.action);
  const jobOptions = localActions.filter((action) => !textOnly && connected && !locked && !stale
    && windowLabel === "main" && restoredObjective === undefined && canPlanLocal(leadAgent, capabilities, action));
  const workbookRequested = jobDraft?.action === publicCells;
  const otherJobs = jobOptions.filter((action) => action !== publicCells);
  const job = jobDraft && jobDraft.binding === dbBinding && jobOptions.includes(jobDraft.action) ? jobDraft.action : undefined;
  const delegation = useDelegateDraft(leadAgent,
    !textOnly && connected && !locked && !stale && restoredObjective === undefined && windowLabel === "main" && canDelegate(leadAgent, capabilities),
    write || redis || sqlite || docx || documentEdit || selectedModel || fileStat || directory || branches || database || !!jobDraft);
  const exclusive = deepSeek || textOnly || selectedModel || delegation.selected || database || !!jobDraft || branches;
  const canPropose = canRequestRedis && capabilities.includes("document.proposals");
  const canInspect = capabilities.includes("local.inspect");
  const trimmedProject = projectId.trim();
  const valid = !remoteUnconfirmed && connected && (!deepSeek || selectedModel) && !locked && !invalidText && (!modelReview || selectedModel) && (!dbDraft || database) && (!jobDraft || !!job) && delegation.valid && !stale && (!terminal || (!program.blocked && validPrompt(objective))) && !!objective.trim() && !!trimmedProject && !!baseRef.trim() &&
    (!builtIn || (canInspect && trimmedProject.startsWith("/")));

  const chooseAgent = (agent: string) => {
    setLeadAgent(agent);
    setPinned(selection(agent));
    if (agent === deepSeekAgent || agent.startsWith("pty:") || (agent === "acp-v2" && peer?.isolation)) setWrite(false);
    delegation.reset();
    setDbDraft(undefined);
    setJobDraft(undefined);
    setModelReview(false);
    setRedis(false);
    setSqlite(false);
    setDocx(false);
    setFileStat(false);
    setListSelection(undefined);
    setBranchSelection(undefined);
    setDocumentEdit(false);
  };
  const agentOptions = [
    ...LEAD_AGENTS.filter((name) => name !== "Taomni Built-in" || canInspect).map((name) => ({ value: name, label: name, disabled: false })),
    ...(offerDeepSeek || deepSeek ? [{ value: deepSeekAgent, label: deepSeekAgent, disabled: !offerDeepSeek }] : []),
    ...(peer || v2 ? [{ value: "acp-v2", label: "ACP v2", disabled: !peer }] : []),
    ...presets.map((p) => ({ value: "pty:" + p.id, label: "PTY · " + p.name + " · " + p.version, disabled: false })),
    ...(terminal && !preset ? [{ value: leadAgent, label: "PTY", disabled: true }] : []),
  ];

  const handleDispatch = async () => {
    if (!valid || submitting || (terminal && !terminalOwner.current())
      || (remote && !planOwner.current())) return;
    setSubmitting(true);
    try {
      const ok = await onSubmit({
        objective, projectId, baseRef, leadAgent, allowWrite: !builtIn && !terminal && !textOnly && write,
        requestRedisVersion: canRequestRedis && redis,
        requestSqliteDescription: canRequestRedis && sqlite,
        requestDocxRead: canRequestRedis && docx,
        requestFileStat: canRequestRedis && fileStat,
        ...(directory ? { requestDirectory: true } : {}),
        ...(branches ? { requestBranches: true } : {}),
        requestDocumentEdit: canPropose && documentEdit,
        ...(job ? isNote(job) ? { noteAction: job } : { workspaceAction: job } : {}),
        ...(database && dbDraft && remoteSessionAction(dbDraft.action) ? { remoteCheck: dbDraft.action } : {}),
        ...(database && dbDraft?.action === databaseAction ? { requestPostgres: true } : {}),
        ...(database && dbDraft?.action === pgForeignKeyAction ? { requestPostgresForeignKey: true } : {}),
        ...(database && dbDraft?.action === pgStatsAction ? { requestPostgresStats: true } : {}),
        ...(database && (dbDraft?.action === pgIndexesAction || dbDraft?.action === mysqlIndexesAction)
          ? { indexAction: dbDraft.action } : {}),
        ...(database && dbDraft?.action === hbaseAction ? { requestHbaseFlag: true } : {}),
        ...(database && dbDraft?.action === hbaseFlagsAction ? { requestHbaseFlags: true } : {}),
        ...(database && dbDraft?.action === mysqlAction ? { requestMysql: true } : {}),
        ...(database && dbDraft?.action === mariaAction ? { requestMariadb: true } : {}),
        ...(database && dbDraft?.action === panweiAction ? { requestPanwei: true } : {}),
        ...(database && dbDraft?.action === clickhouseAction ? { requestClickhouse: true } : {}),
        ...(database && dbDraft?.action === starrocksAction ? { requestStarrocks: true } : {}),
        ...(database && dbDraft?.action === trinoAction ? { requestTrino: true } : {}),
        ...(database && dbDraft?.action === prestoAction ? { requestPresto: true } : {}),
        ...(database && dbDraft?.action === sqlserverAction ? { requestSqlserver: true } : {}),
        ...(database && dbDraft?.action === oracleAction ? { requestOracle: true } : {}),
        ...(database && dbDraft?.action === redisKeysAction ? { redisProjection: "keys" as const } : {}),
        ...(database && dbDraft?.action === redisSetAction ? { redisProjection: "setMembers" as const } : {}),
        ...(database && dbDraft?.action === redisScoresAction ? { redisProjection: "publicScores" as const } : {}),
        ...(database && dbDraft?.action === redisHashAction ? { redisProjection: "hashFlags" as const } : {}),
        ...(database && dbDraft?.action === redisCountersAction ? { redisProjection: "counters" as const } : {}),
        ...(database && dbDraft?.action === redisFlagAction ? { redisProjection: "boolean" as const } : {}),
        ...(selectedModel ? { requestModel: true } : {}),
        ...(delegation.budget ? { delegateBudget: delegation.budget } : {}),
        ...(v2 && peer ? { acpPeerRef: peer.peerRef } : {}),
        ...(preset ? { ptyPeerRef: preset.peerRef } : {}),
      });
      if (!ok && remote && planOwner.current()) setRemoteUnconfirmed(true);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      title={t("orchestration.newRunTitle")}
      testId="fleet-new-run-modal"
      initialFocus='[data-testid="fleet-new-run-objective"]'
      closeLabel={t("orchestration.newRunCancel")}
      size="wide"
      onCancel={() => { if (!submitting) onClose(); }}
      footer={
        <div className="flex justify-end gap-2">
          <Button disabled={submitting} onClick={onClose}>{t("orchestration.newRunCancel")}</Button>
          <Button
            variant="primary"
            data-testid="fleet-new-run-submit"
            busy={submitting}
            disabled={!valid}
            onClick={() => void handleDispatch()}
          >
            {t("orchestration.newRunConfirm")}
          </Button>
        </div>
      }
    >
      <div className="space-y-3 text-xs">
        {restoredObjective !== undefined && <p data-testid="fleet-continuation-note" role="status">{t("orchestration.continueFrozenHint")}</p>}
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.localHint")}</p>
        <div>
          <label className="block mb-1 font-medium text-[var(--taomni-text)]" htmlFor="fleet-run-objective">
            {t("orchestration.newRunObjective")}
          </label>
          <textarea
            id="fleet-run-objective"
            data-testid="fleet-new-run-objective"
            rows={3}
            value={objective}
            onChange={(e) => setObjective(e.target.value)}
            placeholder={t("orchestration.newRunObjectivePlaceholder")}
            className="w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] p-2 text-xs text-[var(--taomni-text)] focus:outline-none"
          />
        </div>
        <div className="grid grid-cols-3 gap-2">
          <div>
            <label className="block mb-1 text-[var(--taomni-text-muted)]" htmlFor="fleet-run-project">
              {t("orchestration.newRunProject")}
            </label>
            <input
              id="fleet-run-project"
              data-testid="fleet-new-run-project"
              value={projectId}
              onChange={(e) => setProjectId(e.target.value)}
              placeholder={t("orchestration.newRunProjectPlaceholder")}
              className="w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1.5 text-xs text-[var(--taomni-text)]"
            />
          </div>
          <div>
            <label className="block mb-1 text-[var(--taomni-text-muted)]" htmlFor="fleet-run-base">
              {t("orchestration.newRunBaseRef")}
            </label>
            <input
              id="fleet-run-base"
              data-testid="fleet-new-run-base"
              value={baseRef}
              onChange={(e) => setBaseRef(e.target.value)}
              className="w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1.5 text-xs text-[var(--taomni-text)]"
            />
          </div>
          <div>
            {agentOptions.length <= 12 ? <>
              <label className="block mb-1 text-[var(--taomni-text-muted)]" htmlFor="fleet-run-agent">
                {t("orchestration.newRunLeadAgent")}
              </label>
              <select id="fleet-run-agent" data-testid="fleet-new-run-agent" value={leadAgent}
                disabled={submitting} onChange={(e) => chooseAgent(e.target.value)} className="taomni-input w-full">
                {agentOptions.map((option) => <option key={option.value} value={option.value} disabled={option.disabled}>
                  {option.label}
                </option>)}
              </select>
            </> : <>
              <p className="mb-1 text-[var(--taomni-text-muted)]">{t("orchestration.newRunLeadAgent")}</p>
              <ThemedSelect label={t("orchestration.newRunLeadAgent")} testId="fleet-new-run-agent"
                className="w-full" value={leadAgent} disabled={submitting} options={agentOptions} onChange={chooseAgent} />
            </>}
            {v2 && <p role={stale ? "alert" : "status"} data-testid="fleet-acp-peer" className="break-all">
              {stale || !peer ? t("orchestration.acpPeerChanged") : t(peerDescription(peer), {
                name: peer.name, version: peer.version,
              })}
            </p>}
          </div>
        </div>
        {terminal && <div className="space-y-1" data-testid="fleet-pty-plan">
          <p>{t("orchestration.ptyPlan")}</p>
          {program.control}
          {preset?.captureBytes && <p data-testid="fleet-pty-capture-plan">{t("orchestration.ptyCapturePlan")}</p>}
          {preset?.maxInputs && <p>{t("orchestration.ptyLimit", { max: preset.maxInputs })}</p>}
          {stale && <p role="alert">{t("orchestration.ptyChanged")}</p>}
          {!!objective && !validPrompt(objective) && <p role="alert">{t("orchestration.ptyInvalid")}</p>}
        </div>}
        {!builtIn && capabilities.includes("run.plan") && <label className="block">
          {t("orchestration.scope")}
          <select className="taomni-input w-full" data-testid="fleet-new-run-scope"
            disabled={terminal || exclusive || submitting} value={write ? "edit" : "read"} onChange={(event) => setWrite(event.target.value === "edit")}>
            <option value="read">{t(textOnly ? offlineLabel : "orchestration.scopeRead")}</option>
            <option value="edit">{t("orchestration.scopeEdit")}</option>
          </select>
        </label>}
        {delegation.options(submitting)}
        {canRequestModel && <label className="flex min-h-6 items-center gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-request-model"
            disabled={submitting || branches || delegation.selected || database || !!jobDraft || !connected || write || redis || sqlite || docx || fileStat || directory || documentEdit}
            checked={selectedModel} onChange={(event) => setModelReview(event.target.checked)} />
          {t("orchestration.modelPlan")}
        </label>}
        {selectedModel && <p>{t("orchestration.modelPlanDetail")}</p>}
        {deepSeek && <p data-testid="fleet-deepseek-plan" role={stale ? "alert" : "status"}>
          {t(stale ? "orchestration.deepSeekStale" : "orchestration.deepSeekPlan")}
        </p>}
        {gemini && <p data-testid="fleet-gemini-plan">{t("orchestration.geminiPlan")}</p>}
        {invalidText && <p role="alert">{t("orchestration.geminiTextInvalid")}</p>}
        {selectedModel && leadAgent === "Codex" && <p>{t("orchestration.modelResponses")}</p>}
        {(workbookRequested || jobOptions.includes(publicCells)) && (
          <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-request-workbook" checked={workbookRequested}
              disabled={submitting || (!workbookRequested && (!!jobDraft || branches || !!dbDraft || delegation.selected
                || selectedModel || write || redis || sqlite || docx || fileStat || directory || documentEdit))}
              onChange={(event) => setJobDraft(event.target.checked ? { action: publicCells, binding: dbBinding } : undefined)} />
            <span>
              {t("orchestration.publicCellsTitle")}
              <span className="block text-xs text-[var(--taomni-text-muted)]">{t("orchestration.publicCellsPlanScope")}</span>
            </span>
          </label>
        )}
        {!workbookRequested && (otherJobs.length > 0 || jobDraft) && <label className="block">
          {t(jobOptions.includes(includeGraph) || jobOptions.includes(selectedDirectory) || jobOptions.includes(publicArchive) || jobOptions.includes(publicWordTable) || jobOptions.includes(workbookDifferences) || jobOptions.includes(publicProfile) || jobOptions.includes(publicProfiles) || jobOptions.includes(publicDirectory)
            || jobOptions.some(isNote) || jobOptions.includes(chat) || jobOptions.includes(documentOutline) || jobOptions.includes(followChapter) ? "orchestration.localPlan" : "orchestration.jobPlan")}
          <select className="taomni-input w-full" data-testid="fleet-request-job"
            disabled={submitting || branches || !!dbDraft || delegation.selected || selectedModel || write || redis || sqlite || docx || fileStat || directory || documentEdit}
            value={jobDraft?.action ?? ""} onChange={(event) => {
              const action = jobOptions.find((v) => v === event.target.value);
              setJobDraft(action && { action, binding: dbBinding });
            }}>
            <option value="">{t("orchestration.jobNone")}</option>
            {jobDraft && !jobOptions.includes(jobDraft.action) && <option disabled value={jobDraft.action}>{t("orchestration.jobChanged")}</option>}
            {otherJobs.map((action) => <option key={action} value={action}>
              {t(action === debugStep && capabilities.includes(debugSeries) ? "orchestration.stepsTitle" : localTitles[action])}
            </option>)}
          </select>
        </label>}
        {jobDraft && <p role={job ? "status" : "alert"}>{t(job ? job === chat ? "orchestration.offlinePlanHint"
          : job === publicDirectory ? "orchestration.sessionDirectoryPlanHint"
          : job === publicProfiles ? "orchestration.publicProfilesPlanHint"
          : job === debugStep && capabilities.includes(debugSeries) ? "orchestration.stepsPlan"
          : job === debugStep ? "orchestration.debugPlan"
          : job === publicProfile ? "orchestration.publicProfilePlanHint"
          : job === selectedDirectory ? "orchestration.selectedListPlan"
          : job === includeGraph ? "orchestration.includeGraphPlan"
          : job === publicArchive ? "orchestration.archivePlanHint"
          : job === publicWordTable ? "orchestration.workerWordPlanHint"
          : job === workbookDifferences ? "orchestration.diffBookPlanHint"
          : job === publicCells ? "orchestration.publicCellsPlanHint"
          : job === followChapter ? "orchestration.webLinkPlan"
          : job === documentOutline ? "orchestration.webPlanHint"
          : isNote(job) ? "orchestration.notesPlanHint"
          : isProject(job) ? "orchestration.projectPlanHint"
          : (job === "lsp.definition" || job === "lsp.references") && capabilities.includes("lsp.publicHeaders")
            ? "orchestration.headersPlan"
          : (job === "lsp.definition" || job === "lsp.references") && capabilities.includes("lsp.publicHeader")
            ? "orchestration.headerPlan"
          : job === "lsp.rename" && capabilities.includes("lsp.publicRename") ? "orchestration.headerRenamePlan"
          : isLanguage(job) ? "orchestration.languagePlanHint" : "orchestration.jobPlanHint" : "orchestration.jobChanged")}</p>}
        {databaseActions.map((action) => (canRequestDatabase(action) || dbDraft?.action === action)
          && <label key={action} className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox"
              data-testid={"fleet-request-" + databaseOptions[action].id}
              disabled={submitting || branches || delegation.selected || selectedModel || !!jobDraft || write || redis || sqlite || docx || fileStat || directory
                || documentEdit || (!!dbDraft && dbDraft.action !== action)}
              checked={dbDraft?.action === action}
              onChange={(event) => setDbDraft(event.target.checked ? { action, binding: sessionBinding(action) } : undefined)} />
            {t(databaseOptions[action].plan)}
          </label>)}
        {remoteUnconfirmed && <p role="alert">{t("orchestration.remotePlanUnconfirmed")}</p>}
        {dbDraft && !remoteUnconfirmed && <p role={database ? "status" : "alert"}>{t(database
          ? dbDraft.action === objectPathsAction ? "orchestration.objectPathsHint"
            : dbDraft.action === objectFieldsAction ? "orchestration.objectFieldsHint"
            : dbDraft.action === objectListAction ? "orchestration.objectListHint"
            : dbDraft.action === healthAction ? "orchestration.healthHint"
            : dbDraft.action === sftpTextAction ? "orchestration.sftpTextHint"
            : dbDraft.action === sftpReleaseAction ? "orchestration.sftpReleaseHint"
            : objectAction(dbDraft.action) ? "orchestration.objectTaskHint" : remoteAction(dbDraft.action) ? "orchestration.remoteSessionHint"
            : dbDraft.action === hbaseAction ? "orchestration.hbaseHint"
            : dbDraft.action === hbaseFlagsAction ? "orchestration.hbaseFlagsHint"
            : dbDraft.action === mysqlIndexesAction ? "orchestration.mysqlIndexesHint"
            : dbDraft.action === pgForeignKeyAction ? "orchestration.pgForeignKeyHint"
            : dbDraft.action === pgStatsAction ? "orchestration.pgStatsHint"
            : dbDraft.action === mariaAction ? "orchestration.mariaHint"
            : dbDraft.action === panweiAction ? "orchestration.panweiHint"
            : dbDraft.action === clickhouseAction ? "orchestration.clickhouseHint"
            : dbDraft.action === starrocksAction ? "orchestration.starrocksHint"
            : dbDraft.action === trinoAction ? "orchestration.trinoHint"
            : dbDraft.action === prestoAction ? "orchestration.prestoHint"
            : dbDraft.action === sqlserverAction ? "orchestration.sqlserverHint"
            : dbDraft.action === oracleAction ? "orchestration.oracleHint"
            : dbDraft.action === pgIndexesAction ? "orchestration.dbIndexesHint"
            : dbDraft.action === redisSetAction ? "orchestration.redisSetHint"
            : dbDraft.action === redisScoresAction ? "orchestration.redisScoresHint"
            : dbDraft.action === redisHashAction ? "orchestration.redisHashHint"
            : redisAction(dbDraft.action) ? "orchestration.redisHint" : "orchestration.dbPlanHint"
          : dbDraft.action === sshTreeAction ? "orchestration.sshTreeDraftChanged"
          : remoteSessionAction(dbDraft.action) ? "orchestration.remotePlanChanged" : "orchestration.dbChanged")}</p>}
        {canRequestRedis && <label className="flex min-h-6 items-center gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-request-redis-version"
            checked={redis} disabled={exclusive || !connected || submitting} onChange={(e) => setRedis(e.target.checked)} />
          {t("orchestration.requestRedisVersion")}
        </label>}
        {canRequestRedis && <label className="flex min-h-6 items-center gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-request-sqlite-description"
            checked={sqlite} disabled={exclusive || !connected || submitting} onChange={(e) => setSqlite(e.target.checked)} />
          {t("orchestration.requestSqliteDescription")}
        </label>}
        {canRequestRedis && <label className="flex min-h-6 items-center gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-request-docx-read"
            checked={docx} disabled={exclusive || !connected || submitting} onChange={(e) => setDocx(e.target.checked)} />
          {t("orchestration.requestDocxRead")}
        </label>}
        {canRequestRedis && <label className="flex min-h-6 items-center gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-request-file-stat"
            checked={fileStat} disabled={exclusive || !connected || submitting} onChange={(e) => setFileStat(e.target.checked)} />
          {t("orchestration.requestFileStat")}
        </label>}
        {canListBranches && <div className="space-y-1">
          <label className="flex min-h-6 items-center gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid="fleet-request-branches"
              checked={branches} disabled={!branchPlan || submitting || write || redis || sqlite || docx || fileStat
                || directory || documentEdit || selectedModel || delegation.selected || !!dbDraft || !!jobDraft}
              onChange={(e) => setBranchSelection(e.target.checked ? branchPlan : undefined)} />
            {t("orchestration.branchesRequest")}
          </label>
          <p className="text-[var(--taomni-text-muted)]">{t("orchestration.branchesPlan")}</p>
        </div>}
        {canList && <label className="flex min-h-6 items-center gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-request-directory"
            checked={directory} disabled={exclusive || !directoryPlan || submitting}
            onChange={(e) => setListSelection(e.target.checked ? directoryPlan : undefined)} />
          {t("orchestration.requestDirectory")}
        </label>}
        {canPropose && <label className="flex min-h-6 items-center gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-request-document-edit"
            checked={documentEdit} disabled={exclusive || !connected || submitting} onChange={(e) => setDocumentEdit(e.target.checked)} />
          {t("orchestration.requestDocumentEdit")}
        </label>}
        {capabilities.includes("run.tools") && <FleetAgentCapabilities key={generation} selected={leadAgent}
          programs={presets} leads={submitting ? [] : agentOptions} held={stale || (terminal && program.blocked)} />}
        {error && <p role="alert">{branches ? t("orchestration.branchesError") : error === "orch.error.delegatePlanChanged" ? t("orchestration.delegateStale") : builtIn && /^orch\.error\.(invalidPath|git|invalidCommit)/.test(error) ? t("orchestration.gitUnavailable") : error}</p>}
        {builtIn && !projectId.trim().startsWith("/") && <p>{t("orchestration.localPath")}</p>}
        {objective.trim() && (
          <div className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-2.5">
            <div className="font-medium text-[var(--taomni-text)] mb-1.5">{t("orchestration.newRunPreviewTitle")}</div>
            <ol className="list-decimal pl-4 space-y-1 text-[var(--taomni-text-muted)]">
              {exclusive || terminal ? <li>{t(textOnly ? offlineLabel : delegation.selected ? "orchestration.delegateStep" : "orchestration.planStep1")} · {objective.trim().slice(0, 48)} ({leadAgent})</li>
                : builtIn ? <>
                <li>{t("orchestration.inspectTree")} · {objective.trim().slice(0, 48)}</li>
                <li>{t("orchestration.inspectIndex")} · {projectId} @ {baseRef}</li>
                <li>{t("orchestration.inspectWorktree")}</li>
              </> : <>
              <li>{t("orchestration.planStep1")}: {objective.trim().slice(0, 48)} ({leadAgent})</li>
              <li>{t("orchestration.planStep2")} ({projectId} @ {baseRef}) · {t("orchestration.unlocks", { step: 1 })}</li>
              <li>{t("orchestration.planStep3")} (Codex · {t("orchestration.unlocks", { step: 2 })})</li>
              </>}
            </ol>
            <p data-testid="fleet-plan-scope" className="mt-2">
              {t(textOnly ? workspacePeer(peer) ? "orchestration.acpWorkspaceScope"
                : "orchestration.acpTextScope" : builtIn ? "orchestration.limited" : write ? "orchestration.scopeEdit" : "orchestration.scopeNote")}
              {job && " · " + job}
              {database && " · " + dbDraft?.action}
              {selectedModel && " · model.request"}
              {delegation.selected && " · delegate.task"}
              {delegation.childStatus && " · delegate.status"}
              {terminal && " · pty.review"}
              {canRequestRedis && redis && " · redis.info_readonly"}
              {canRequestRedis && sqlite && " · db.describe_table"}
              {canRequestRedis && docx && " · viewer.read_docx"}
              {canRequestRedis && fileStat && " · fs.stat"}
              {directory && " · fs.list"}
              {branches && " · git.list_branches"}
              {canPropose && documentEdit && " · document.edit"}
            </p>
          </div>
        )}
      </div>
    </Modal>
  );
}
