import { subscribeTaskFlow } from "./orchestrationTaskFlow";
import { subscribeFeedLinks } from "./orchestrationFeedLinks";
import { subscribeReadHandoff } from "./orchestrationHandoff";
import { stubSlotReview } from "./orchestrationSlots";
import { sampleTask } from "./orchestrationSampleInput";
import { subscribeGeminiPlan } from "./orchestrationGeminiPlan";
import { authorizeDirectoryFixture, directoryPageFixture, subscribeDirectoryLimit } from "./orchestrationDirectoryLimit";
import { subscribeTaskNotice } from "./orchestrationTaskNotice";
import { subscribeTaskCopy } from "./orchestrationTaskCopy";
import { subscribeSerialFixture } from "./orchestrationSerial";
import { subscribeInterfaceFixture } from "./orchestrationInterfaces";
import { subscribeSqliteReceipts } from "./orchestrationSqliteReceipt";
import { prepareComparisonFixture, subscribeComparisonFixture } from "./orchestrationComparison";
import { subscribeCalculatorExample } from "./orchestrationCalculatorRates";
import { subscribeModuleExample } from "./moduleActivation";
import { ptyMultiple, ptyPreset, ptyViewportFixture } from "./orchestrationAccounts";
import type {
  OrchestrationApproval,
  OrchestrationQuestion,
  OrchestrationRun,
  OrchestrationSubscriptionSnapshot,
  OrchestrationTask,
} from "../../lib/orchestration/ipc";
import { budgetRenewalFixtureActive } from "./orchestrationBudget";
import { addDocumentReview } from "./orchestrationCli";
import { usagePricingFixture } from "./orchestrationUsage";

export const SAMPLE_DIFF_LINES = [
  { line: 40, kind: "ctx" as const, text: "export async function handleCallback(event: PaymentEvent) {" },
  { line: 41, kind: "ctx" as const, text: "  const merchantId = event.merchantId;" },
  { line: 42, kind: "del" as const, text: "  const key = event.id;" },
  { line: 43, kind: "add" as const, text: "  const key = `${merchantId}:${event.provider}:${event.id}`;" },
  { line: 44, kind: "add" as const, text: "  if (await ledger.hasCommitted(key)) return { duplicate: true };" },
  { line: 45, kind: "ctx" as const, text: "  return ledger.writeIdempotent(key, event.amountCents);" },
  { line: 46, kind: "ctx" as const, text: "}" },
];

interface SubscriptionState {
  fixtureApplied?: string;
  generation: string;
  seq: number;
  maxConcurrentSlots: number;
  slotRevision?: number;
  slotConflictDone?: boolean;
  runs: OrchestrationRun[];
  tasks: OrchestrationTask[];
  approvals: OrchestrationApproval[];
  questions: OrchestrationQuestion[];
}

const historyModes = ["history", "historyBudget", "historyFull", "historyInvalid"];

function coordinatorPreview(task: OrchestrationTask, mode: string | null) {
  const source = {
    parentTaskId: task.id, dispatchId: task.activeDispatchId!,
    revision: task.revision, runId: task.runId, agentId: "Codex", turnNano: "125000000",
    committedNano: "125000000", limitNano: "500000000", expiresAtMs: Date.now() + 600_000,
  };
  if (historyModes.includes(mode ?? "")) {
    const ready = (digit: string) => ({ taskId: "task-" + digit.repeat(32), state: "ready" as const, leaf: null });
    const full = mode === "historyFull";
    const short = mode === "historyBudget";
    const coordinatorHistory: NonNullable<OrchestrationTask["coordinatorHistory"]> = {
      ...source, branchCount: full ? 8 : mode === "historyInvalid" ? 3 : 2,
      reason: full ? "branchLimit" : short ? "budget" : "coordinatorFirst",
      committedNano: full ? "1125000000" : "285000004", limitNano: full ? "2500000000" : short ? "660000003" : "875000000",
      branches: full ? Array.from({ length: 8 }, (_, index) => ready(String(index))) : [
        { taskId: "task-" + "a".repeat(32), state: "completed", settledNano: "20000003",
          settlementOrder: short ? "childFirst" : "coordinatorFirst",
          leaf: { taskId: "task-" + "b".repeat(32), state: "completed", settledNano: "15000001" } },
        ready("c"),
      ],
    };
    return { coordinatorHistory };
  }
  const base = { ...source, review: "d".repeat(64) };
  const route = new URLSearchParams(location.search).get("alternate");
  const other = route ? { alternateCoordinator: {
    review: (route === "stale" ? base.review : "1".repeat(64)),
    targetAgentId: "Claude Code" as const, signedLogin: route === "signed",
  } } : {};
  if (!mode) return { subCoordinator: base, ...other };
  const unused = mode === "unused";
  const closed = unused || mode === "closed";
  const settled = closed || mode === "settled" || mode === "unclear";
  return { ...other, additionalCoordinator: {
    ...base, review: "7".repeat(64), committedNano: unused ? "270000003" : closed ? "285000004" : settled ? "390000001" : "500000000",
    limitNano: mode === "short" ? "874999999" : "875000000",
    siblings: [
      { taskId: "task-" + "a".repeat(32),
        ...(closed ? { state: "completed" as const, settledNano: "20000003" } : { state: "running" as const }),
        ...(unused ? { unusedAssignment: true as const } : {}),
        leaf: unused ? null : settled ? { taskId: "task-" + "b".repeat(32), state: "completed" as const,
          settledNano: mode === "unclear" ? "unknown" : "15000001" }
          : { taskId: "task-" + "b".repeat(32), state: "ready" as const } },
      { taskId: "task-" + "c".repeat(32), state: "ready" as const, leaf: null,
        ...(mode === "mixed" ? { agentId: "Claude Code" as const } : {}) },
    ],
  } };
}

let ptyExitSubscription = 0;

export function subscriptionFixture(
  state: SubscriptionState,
  lines: NonNullable<OrchestrationTask["review"]>["lines"],
): OrchestrationSubscriptionSnapshot {
  const evidence = ["1", "stale"].includes(new URLSearchParams(window.location.search).get("accountEvidence") ?? "")
    ? ["provider.accountEvidence"] : [];
  const fixture = new URLSearchParams(window.location.search).get("fleetFixture");
  const coordinators = new URLSearchParams(location.search).get("coordinators");
  const codexResident = fixture === "codex-resident";
  const claudeResident = fixture === "claude-resident";
  const approvalDelivery = claudeResident || codexResident || fixture === "acp-resident";
  const residentHistory = approvalDelivery && new URLSearchParams(location.search).get("residentHistory") === "1";
  const residentAgent = residentHistory
    ? claudeResident ? "Claude Code:sonnet" : codexResident ? "openai-codex:GPT-5" : "Gemini : project/model:2"
    : claudeResident ? "Claude Code" : codexResident ? "Codex" : "ACP · Gemini";
  const mac = fixture === "acp-macos";
  const linuxText = fixture === "acp-linux" && !new URLSearchParams(location.search).has("workspace");
  const linuxWorkspace = fixture === "acp-linux-workspace" && new URLSearchParams(location.search).get("workspace") === "1";
  const textOnly = fixture === "acp-text" || mac || linuxText || linuxWorkspace;
  const output = textOnly && new URLSearchParams(location.search).get("output") === "1";
  const workspace = textOnly && new URLSearchParams(location.search).get("workspace") === "1";
  const textPeer = (linuxWorkspace ? "4" : workspace ? (mac ? "8" : "9") : mac ? "e" : linuxText ? "3" : "d").repeat(64);
  const ptyReview = fixture === "pty-review" || fixture === "pty-follow";
  const ptyExit = fixture === "pty-interrupted-exit";
  const missingExit = ptyExit && new URLSearchParams(location.search).get("receipt") === "missing";
  const multiLine = fixture === "pty-follow" && ptyViewportFixture() ? {
    ...ptyMultiple, viewport: true as const,
    ...(new URLSearchParams(location.search).has("capture") ? { captureBytes: 65536 as const } : {}),
  } : ptyMultiple;
  const prChecks = fixture === "run-tools" && ["1", "changed"].includes(new URLSearchParams(location.search).get("prChecks") ?? "");
  const branches = fixture === "run-tools" && ["1", "changed"].includes(new URLSearchParams(window.location.search).get("branches") ?? "");
  const directory = fixture === "run-tools" && new URLSearchParams(window.location.search).get("directory") === "1";
  const recovery = fixture === "acp-recovery";
  const fencedBackground = recovery && new URLSearchParams(location.search).get("fencedBackground") === "1";
  const backgroundResume = recovery && new URLSearchParams(location.search).get("backgroundResume") === "1";
  const mixed = backgroundResume && new URLSearchParams(location.search).get("backgroundHistoryResume") === "1";
  const tree = backgroundResume && !mixed && new URLSearchParams(location.search).get("backgroundTreeResume") === "1";
  const treeHistory = tree && new URLSearchParams(location.search).get("backgroundTreeHistoryResume") === "1";
  const directTree = treeHistory && new URLSearchParams(location.search).get("retiredChildren") === "1";
  const resident = recovery && new URLSearchParams(location.search).get("resident") === "1";
  const link = fixture === "public-link";
  const document = link || fixture === "public-document";
  const localChat = fixture === "local-chat";
  const sessionDirectory = fixture === "session-directory";
  const profileNames = fixture === "public-profiles";
  const profileName = fixture === "public-profile";
  const selectedDirectory = fixture === "selected-directory";
  const includeGraph = fixture === "include-graph";
  const publicArchive = fixture === "public-archive";
  const publicWord = fixture === "public-word-table";
  const compareBook = fixture === "workbook-differences";
  const publicBook = fixture === "public-workbook";
  const notes = fixture === "note-session";
  const discoverHeaders = fixture === "language-job" && new URLSearchParams(location.search).get("discover") === "1";
  const navigateHeaders = fixture === "language-job" && new URLSearchParams(location.search).get("navigate") === "1";
  const debug = fixture === "debug-step";
  const language = fixture === "language-job";
  const projectJob = fixture === "workspace-job" && !!new URLSearchParams(location.search).get("projectInputs");
  const job = includeGraph || selectedDirectory || debug || fixture === "workspace-job" || sessionDirectory || profileNames || profileName || publicArchive || publicWord || compareBook || publicBook || notes || localChat || document || language;
  const pgIndexes = fixture === "postgres-indexes";
  const foreignKey = fixture === "postgres-foreign-key";
  const stats = fixture === "postgres-stats";
  const mysqlIndexes = fixture === "mysql-indexes";
  const mysql = fixture === "mysql-session";
  const maria = fixture === "mariadb-session";
  const panwei = fixture === "panweidb-session";
  const clickhouse = fixture === "clickhouse-session";
  const starrocks = fixture === "starrocks-session";
  const trino = fixture === "trino-session";
  const presto = fixture === "presto-session";
  const sqlserver = fixture === "sqlserver-session";
  const oracle = fixture === "oracle-session";
  const redis = fixture === "redis-session";
  const hbase = fixture === "hbase-flag";
  const hbaseFlags = fixture === "hbase-flags";
  const setMembers = fixture === "redis-set-members";
  const publicScores = fixture === "redis-public-scores";
  const hashFlags = fixture === "redis-hash-flags";
  const counters = fixture === "redis-counters";
  const objectPaths = fixture === "object-paths";
  const storage = objectPaths || fixture === "storage-session";
  const objectFields = objectPaths || storage && new URLSearchParams(window.location.search).get("objectFields") === "1";
  const prefixList = storage && new URLSearchParams(window.location.search).get("prefixList") === "1";
  const remote = fixture === "ssh-session";
  const sshTree = remote && new URLSearchParams(window.location.search).has("sshTree");
  const sftpRelease = remote && new URLSearchParams(window.location.search).has("publicRelease");
  const health = remote && new URLSearchParams(window.location.search).has("publicHealth");
  const sftpText = remote && !sftpRelease && new URLSearchParams(window.location.search).has("publicText");
  const databaseReview = hbaseFlags || oracle || sqlserver || presto || trino || starrocks || clickhouse || panwei || maria || stats || foreignKey || publicScores || setMembers || hashFlags || hbase || fixture === "postgres-session" || pgIndexes || mysqlIndexes || mysql || redis || counters || remote || storage;
  const deepSeek = fixture === "deepseek-review" || fixture === "deepseek-result";
  const gemini = fixture === "gemini-review" || fixture === "gemini-result";
  const responsesReview = fixture === "responses-review";
  const modelReview = deepSeek || gemini || responsesReview || fixture === "model-stream" || fixture === "account-limits" || fixture === "model-review" || fixture === "model-exercise";
  if (fixture === "profile-review" || fixture === "writer-busy") {
    throw new Error(JSON.stringify({
      code: "RUNTIME_UNAVAILABLE",
      retryable: false,
      messageKey: fixture === "writer-busy" ? "orch.error.writerBusy" : "orch.error.windowsProfileReview",
    }));
  }
  if ((fixture === "settled-retry" || fixture === "archived-run" || fixture === "cancelled-plan") && state.fixtureApplied !== fixture) {
    state.fixtureApplied = fixture;
    state.runs = state.runs.map((run) => run.id === "run-billing-1" ? { ...run, state: fixture === "archived-run" ? "archived" : "settled" } : run);
    state.tasks = state.tasks.map((task) => task.runId === "run-billing-1"
      ? fixture === "cancelled-plan"
        ? { ...task, planOnly: false, state: "cancelled", dispatchState: null, attemptCount: 0,
            activeDispatchId: null, failureReason: "PLAN_CANCELLED_UNAPPROVED", retryBlocked: true,
            uiKind: "done" }
        : { ...task, state: task.id === "T-143" ? "failed" : "completed", dispatchState: "settled",
            activeDispatchId: null, failureReason: null, retryBlocked: false, uiKind: "done" }
      : task);
  }
  const saved = fixture === "catalog-review" && new URLSearchParams(location.search).get("savedPreset");
  if (saved && ["terminal", "preview", "local", "stage", "qualified"].includes(saved)
    && state.fixtureApplied !== "catalog-" + saved) {
    state.fixtureApplied = "catalog-" + saved;
    const leadAgent = saved === "terminal" ? "aider" : saved === "preview" ? "ACP v2 Preview"
      : saved === "local" ? "builtin-llm" : saved === "qualified" ? "codex:aider" : "Codex";
    const runId = "run-billing-1";
    state.runs = state.runs.map((run) => run.id === runId ? { ...run, leadAgent } : run);
    state.tasks = state.tasks.map((task) => task.runId !== runId ? task : {
      ...task, state: task.id === "T-141" ? "ready" : "pending", uiKind: "work",
      agentId: task.id === "T-143" ? "Codex" : saved === "stage" && task.id === "T-142" ? "Qwen Code" : leadAgent,
      activeDispatchId: null, dispatchState: null, attemptCount: 0, planOnly: true,
      requestedScope: ["worktree:read", "worktree:write"],
    });
    state.approvals = state.approvals.filter((row) => row.runId !== runId);
    state.questions = state.questions.filter((row) => !state.tasks.some((t) => t.id === row.taskId && t.runId === runId));
  }
  if (fixture === "approval-queue") addDocumentReview(state.approvals);
  if (fixture === "history-index") prepareComparisonFixture(state);
  const subscriptionId = ptyExit ? "sub-" + (++ptyExitSubscription).toString(16).padStart(32, "0") : `sub-browser-${Date.now()}`;
  subscribeReadHandoff(state, fixture, subscriptionId);
  const activeSlots = state.tasks.filter((t) => !(ptyExit && ["T-141", "T-142", "T-143"].includes(t.id))
    && !(output && t.id === "T-141")
    && !(residentHistory && ["T-142", "T-143"].includes(t.id))
    && (t.state === "running" || ((approvalDelivery || navigateHeaders || discoverHeaders || publicScores) && t.id === "T-142"))).length;
  const snapshot: OrchestrationSubscriptionSnapshot = {
    subscriptionId,
    ...(!fixture || fixture === "slot-review" ? { windowLabel: "main" } : {}),
    ...(fixture === "personal-mail" || fixture === "personal-ocr" || fixture === "private-voice" || fixture === "owner-workbook" || fixture === "owner-word-table"
      || fixture === "owner-csv" || fixture === "owner-file-pair"
      || fixture === "wsl-list" ? { windowLabel: "main" } : {}),
    // Explicit browser-only renderer fixture. It does not simulate actual
    // provider dispatch or mobile authority.
    ...((recovery || job || databaseReview || fixture === "history-index" || fixture === "checkpoint-quota" || fixture === "run-tools" || fixture === "catalog-review" || fixture === "frozen-run" || fixture === "acp-peer" || textOnly || ptyReview)
      ? { windowLabel: "main", capabilities: ["run.tools", "run.plan", "document.proposals", ...(textOnly || ptyReview || remote || storage || branches ? ["run.approve"] : []), ...(directory ? ["fs.list"] : []), ...(branches ? ["git.list_branches"] : []),
        ...(output ? ["acp.textOutput"] : []),
        ...(linuxWorkspace ? ["acp.linuxWorkspace"] : []),
        ...(output && new URLSearchParams(location.search).has("follow") ? ["acp.textFollowup"] : []),
        ...(output && (new URLSearchParams(location.search).has("original") || new URLSearchParams(location.search).has("turnFile"))
          ? ["acp.contextFollowup", "acp.document", ...(workspace ? ["acp.workspaceSnapshot"] : [])] : []),
        ...(output && new URLSearchParams(location.search).has("turnFile") ? ["acp.turnDocument"] : []),
        ...(output && new URLSearchParams(location.search).has("turnSeries") ? ["acp.turnDocumentSeries"] : []),
        ...(output && workspace && new URLSearchParams(location.search).has("turnWorkspace") ? ["acp.turnWorkspace"] : []),
        ...(output && workspace && new URLSearchParams(location.search).has("turnTables") ? ["acp.turnTables"] : []),
        ...(output && workspace && new URLSearchParams(location.search).has("turnQuotedTables") ? ["acp.turnQuotedTables"] : []),
        ...(output && workspace && new URLSearchParams(location.search).has("turnJsonl") ? ["acp.turnJsonl"] : []),
        ...(output && workspace && new URLSearchParams(location.search).has("turnNdjson") ? ["acp.turnNdjson"] : []),
        ...(output && workspace && new URLSearchParams(location.search).has("turnTsv") ? ["acp.turnTsv"] : []),
        ...(output && workspace && new URLSearchParams(location.search).has("turnColumns") ? ["acp.turnColumns"] : []),
        ...(output && workspace && new URLSearchParams(location.search).has("turnObjects") ? ["acp.turnObjects"] : []),
        ...(output && workspace && new URLSearchParams(location.search).has("turnRecords") ? ["acp.turnRecords"] : []),
        ...(output && workspace && new URLSearchParams(location.search).has("turnSources") ? ["acp.turnSources"] : []),
        ...(prChecks ? ["pr.checks"] : []),
        ...(prChecks && new URLSearchParams(location.search).get("prRefresh") === "1"
          ? ["pr.refresh", ...(new URLSearchParams(location.search).get("feedback") === "1" ? ["pr.feedback"] : []),
            ...(new URLSearchParams(location.search).get("jobs") === "1" ? ["pr.actionsTail"] : [])] : [])] } : {}),
    ...(fixture === "archived-run" && new URLSearchParams(window.location.search).get("artifacts") === "1"
      ? { windowLabel: "main", capabilities: ["artifact.retirement",
        ...(new URLSearchParams(location.search).get("cleanup") === "1" ? ["worktree.recovery",
          ...(new URLSearchParams(location.search).get("retained") === "1" ? ["worktree.retained"] : []),
          ...(new URLSearchParams(location.search).get("retainedTree") === "1" ? ["worktree.retainedTree"] : []),
          ...(new URLSearchParams(location.search).get("retainedIndex") === "1" ? ["worktree.retainedIndex"] : []),
          ...(new URLSearchParams(location.search).get("retainedIndexV3") === "1" ? ["worktree.retainedIndexV3"] : []),
          ...(new URLSearchParams(location.search).get("retainedIndexV4") === "1" ? ["worktree.retainedIndexV4"] : []),
          ...(new URLSearchParams(location.search).get("stageRecovery") === "1" ? ["worktree.stageRecovery"] : []),
          ...(new URLSearchParams(location.search).get("conflictRecovery") === "1" ? ["worktree.conflictRecovery"] : []),
          ...(new URLSearchParams(location.search).get("copyReconciliation") === "1" ? ["worktree.copyReconciliation"] : []),
          ...(new URLSearchParams(location.search).get("retainedConflicts") === "1" ? ["worktree.retainedConflicts"] : []),
          ...(new URLSearchParams(location.search).get("retainedPackedConflicts") === "1" ? ["worktree.retainedPackedConflicts"] : []),
          ...(new URLSearchParams(location.search).get("retainedPackedOfsConflicts") === "1" ? ["worktree.retainedPackedOfsConflicts"] : []),
          ...(new URLSearchParams(location.search).get("retainedPackedRefConflicts") === "1" ? ["worktree.retainedPackedRefConflicts"] : []),
          ...(new URLSearchParams(location.search).get("registration") === "1" ? ["worktree.registration"] : []),
          ...(new URLSearchParams(location.search).get("unregistered") === "1" ? ["worktree.unregistered"] : [])] : [])] } : {}),
    ...(fixture === "archived-run" && new URLSearchParams(window.location.search).get("undoCopies") === "1"
      ? { windowLabel: "main", capabilities: ["document.expiry"] } : {}),
    ...(fixture === "usage-calendar" ? { windowLabel: "main", capabilities: ["usage-ledger", "usage.calendar",
      ...(["1", "bad"].includes(new URLSearchParams(location.search).get("attribution") ?? "")
        ? ["usage.dispatchAttribution"] : [])] } : {}),
    ...(fixture === "model-files" ? { windowLabel: "main", capabilities: ["model.artifacts"] } : {}),
    ...(fixture === "dev-profiles" ? { windowLabel: "main", capabilities: ["session.devBrowser"] } : {}),
    ...(fixture === "library-copy" ? { windowLabel: "main", capabilities: ["session.devBrowser", "session.copyPublic"] } : {}),
    ...(fixture === "note-owner" ? {
      windowLabel: "main", capabilities: new URLSearchParams(window.location.search).get("versions") === "1"
        ? ["notes.ownerWrite", "notes.ownerVersion", ...(new URLSearchParams(window.location.search).get("versionHistory") === "1"
          ? ["notes.ownerHistory", ...(new URLSearchParams(window.location.search).get("versionRedo") === "1"
            ? ["notes.ownerRedo", ...(new URLSearchParams(location.search).get("versionRetained") === "1"
              ? ["notes.ownerRetained"] : [])] : [])] : [])] : ["notes.ownerWrite"],
    } : {}),
    ...(fixture === "usage-import" ? { windowLabel: "main", capabilities: ["usage.import.progress", "usage.import.source", "usage-ledger"] } : {}),
    ...(fixture === "sub-coordinator" ? { windowLabel: "main",
      capabilities: ["delegate.plan", "delegate.status", "delegate.subCoordinator", "run.plan",
        ...(["signed", "unsigned", "stale"].includes(new URLSearchParams(location.search).get("alternate") ?? "")
          ? ["delegate.alternateCoordinator"] : []),
        ...(["settled", "unclear", "closed", "unused"].includes(coordinators ?? "") ? ["delegate.settledLeaf"] : []),
        ...(coordinators === "closed" || coordinators === "unused" ? ["delegate.closedBranch"] : []),
        ...(coordinators === "unused" ? ["delegate.unusedAssignment"] : []),
        ...(historyModes.includes(coordinators ?? "")
          ? ["delegate.coordinatorHistory", "delegate.closedBranch", "delegate.settledLeaf"] : []),
        ...(coordinators && coordinators !== "old" ? ["delegate.additionalCoordinator"] : [])] } : {}),
    ...(fixture === "worktree-input" ? { windowLabel: "main", capabilities: ["worktree.input", "run.plan",
      ...(new URLSearchParams(location.search).has("generator") ? ["worktree.setup"] : [])] } : {}),
    ...(fixture === "delegate-plan" ? { windowLabel: "main", capabilities: ["delegate.plan", "delegate.status", "run.plan", "run.tools", "model.review"] } : {}),
    ...(textOnly && new URLSearchParams(window.location.search).get("document") === "1"
      ? { windowLabel: "main", capabilities: ["run.tools", "run.plan", "run.approve", "acp.document",
        ...(linuxWorkspace ? ["acp.linuxWorkspace"] : []), ...(workspace ? ["acp.workspaceSnapshot"] : [])] } : {}),
    ...(recovery ? { windowLabel: "main", capabilities: ["run.plan", "run.tools", "acp.interrupt",
      ...(mixed || tree ? ["acp.cancel"] : [])] } : {}),
    ...(fixture === "acp-interrupt" ? { windowLabel: "main", capabilities: ["acp.interrupt"] } : {}),
    ...(approvalDelivery || ptyExit ? { windowLabel: "main" } : {}),
    ...(fixture === "acp-background" ? { windowLabel: "main", capabilities: ["acp.cancel"] } : {}),
    ...(modelReview ? { windowLabel: "main", capabilities: ["run.plan", "run.approve", "run.tools", "model.review", "document.proposals",
      ...(deepSeek ? ["model.deepseekChat", "provider.accounts"] : []),
      ...(gemini ? ["model.gemini", "provider.accounts",
        ...(new URLSearchParams(location.search).get("geminiDialog") === "1" ? ["model.geminiDialog"] : [])] : []),
      ...(fixture === "account-limits" ? ["provider.accounts", ...evidence] : []), ...(responsesReview ? ["model.responses",
        ...(new URLSearchParams(location.search).get("responsesJson") === "1" ? ["model.responsesJson"] : [])] : [])] } : {}),
    ...(fixture === "account-review" || fixture === "account-rotation" ? { windowLabel: "main",
      capabilities: ["provider.accounts", ...evidence,
        ...(new URLSearchParams(window.location.search).has("windowSeries") ? ["provider.windowSeries"] : []),
        ...(new URLSearchParams(window.location.search).has("nextWindow") ? ["provider.nextWindow"] : [])] } : {}),
    ...(usagePricingFixture() ? { capabilities: ["usage-ledger",
      ...(new URLSearchParams(window.location.search).get("settlement") ? ["billing.settlement"] : []),
      ...(new URLSearchParams(window.location.search).get("billingWindow") === "changed"
        ? ["billing.settlementWindow"] : []),
      ...(new URLSearchParams(window.location.search).get("billingWindow") === "extended"
        ? ["billing.settlementWindow", "billing.settlementExtended"] : [])] } : {}),
    ...(usagePricingFixture() && new URLSearchParams(window.location.search).get("inbox") === "1"
      ? { windowLabel: "main", capabilities: ["usage-ledger", "billing.inbox", "billing.delivery",
        ...(new URLSearchParams(window.location.search).has("issuerPickup") ? ["billing.deliveryPickup"] : [])] } : {}),
    ...(fixture === "subscription-balance" ? { windowLabel: "main", capabilities: ["usage-ledger", "billing.subscription",
      ...(["bulk", "limit"].includes(new URLSearchParams(window.location.search).get("reportCompare") ?? "") ? ["billing.comparisonScan"] : []),
      ...(new URLSearchParams(window.location.search).get("reportInbox") === "1" ? ["billing.subscriptionInbox"] : [])] } : {}),
    ...(budgetRenewalFixtureActive() ? { windowLabel: "main", capabilities: ["run.tools",
      ...(new URLSearchParams(window.location.search).get("signedCycle") ? ["billing.boundary", "billing.turnBoundary"] : []),
      ...(new URLSearchParams(window.location.search).get("signedCycle") === "group" ? ["billing.sharedBoundary"] : []),
      ...(["bulk", "bulk-limit"].includes(new URLSearchParams(window.location.search).get("signedCycle") ?? "")
        ? ["billing.sharedBoundary", "billing.triggerBoundary", "billing.periodScan"] : []),
      ...(["sources", "sources-mismatch"].includes(new URLSearchParams(window.location.search).get("signedCycle") ?? "")
        ? ["billing.sharedBoundary", "billing.triggerBoundary", "billing.periodScan", "billing.sourceBoundary",
          ...(new URLSearchParams(window.location.search).get("periodWindows") ? ["billing.periodWindows"] : []),
          ...(new URLSearchParams(window.location.search).get("independentPeriods") ? ["billing.independentPeriods"] : []),
          ...(["personal", "withdraw", "replace"].includes(new URLSearchParams(location.search).get("independentPeriods") ?? "")
            ? ["billing.independentLimit"] : []),
          ...(new URLSearchParams(location.search).get("independentPeriods") === "restricted"
            ? ["billing.independentLimit", "billing.restrictedRenewal", "billing.restrictedContinuation",
              ...(new URLSearchParams(location.search).get("continuation") === "group" ? ["billing.restrictedGroup", "billing.restrictedSubset", "billing.restrictedReplacement", "billing.restrictedUnused", "billing.restrictedInactive", "billing.restrictedMixed", "billing.restrictedLapsed", "billing.restrictedExpiredPayers",
                ...(new URLSearchParams(location.search).has("exhaustedPayers") ? ["billing.restrictedExhaustedPayers"] : []),
                ...(new URLSearchParams(location.search).has("endedPayers") ? ["billing.restrictedEndedPayers"] : []),
                ...(new URLSearchParams(location.search).has("voluntaryPayers") ? ["billing.restrictedVoluntaryPayers"] : []),
                ...(new URLSearchParams(location.search).has("expiredRoster") ? ["billing.restrictedExpiredRoster"] : [])] : [])] : []),
          ...(new URLSearchParams(window.location.search).get("localPeriod") ? ["billing.periodRollover"] : []),
          ...(new URLSearchParams(window.location.search).get("accountPeriod")?.startsWith("runs") ? ["billing.accountRunsRollover"] : []),
          ...(new URLSearchParams(window.location.search).get("accountPeriod")?.startsWith("runs-projects")
            ? ["billing.accountProjectsRollover"] : []),
          ...(new URLSearchParams(window.location.search).get("accountPeriod")?.startsWith("runs-projects-rotations")
            ? ["billing.accountProjectRotations"] : []),
          ...(new URLSearchParams(location.search).has("fleetIdle") ? ["billing.accountIdleWindows"] : []),
          ...(new URLSearchParams(window.location.search).get("accountPeriod")?.startsWith("runs-projects-rotations-cycles")
            ? ["billing.accountSharedCycles"] : []),
          ...(new URLSearchParams(window.location.search).get("accountPeriod") ? ["billing.accountRollover"] : [])] : []),
      ...(new URLSearchParams(window.location.search).get("signedCycle") === "trigger" ? ["billing.sharedBoundary", "billing.triggerBoundary"] : [])] } : {}),
    generation: state.generation,
    watermarkSeq: String(state.seq),
    runs: [...(ptyReview ? state.tasks.filter((task) => ["T-141", "T-142", "T-143"].includes(task.id)).map((task) => ({
      ...state.runs.find((run) => run.id === task.runId)!, id: "pty-" + task.id, leadAgent: "pty:aider",
      objective: "Explain the public example",
    })) : []), ...state.runs.map((run) => fixture === "frozen-run" && run.id === "run-billing-1"
      ? { ...run, state: "frozen" as const }
      : fixture === "worktree-input" && run.id === "run-billing-1" ? { ...run, projectId: "/qa/projects/analysis" }
      : branches && run.id === "run-billing-1" ? { ...run, projectId: "/qa/projects/branches", baseRef: "main" }
      : responsesReview && run.id === "run-billing-1" ? { ...run, leadAgent: "Codex" } : run)],
    tasks: state.tasks.map((task) => ({
      ...task,
      ...(fixture === "worktree-input" ? sampleTask(task) : {}),
      ...(job && (!(includeGraph || selectedDirectory) || task.id === "T-141") && (["T-141", "T-142"].includes(task.id) || (language && task.id === "T-143")) ? {
        state: "running" as const, uiKind: "work" as const, dispatchState: "active" as const,
        requestedScope: ["worktree:read", debug ? "dap.start" : language ? (task.id === "T-141" ? "lsp.rename" : task.id === "T-142" ? "lsp.references" : "lsp.definition")
          : link ? "browser.click"
          : document ? "browser.snapshot"
          : localChat ? "llm.chat"
          : sessionDirectory ? "session.read_public_directory"
          : profileNames ? "session.read_public_profiles"
          : profileName ? "session.read_public_profile"
          : selectedDirectory ? "fs.list_selected"
          : includeGraph ? "workspace.include_graph"
          : publicArchive ? "archive.list_public"
          : publicWord ? "viewer.read_public_docx_table"
          : compareBook ? "viewer.compare_public_xlsx"
          : publicBook ? "viewer.read_public_xlsx"
          : notes ? (task.id === "T-141" ? "notes.search" : "notes.read")
          : projectJob ? (task.id === "T-141" ? "workspace.build_project" : "workspace.test_project")
          : task.id === "T-141" ? "workspace.build" : "workspace.test"],
      } : {}),
      ...(databaseReview && ["T-141", "T-142"].includes(task.id) ? {
        state: "running" as const, uiKind: "work" as const,
        dispatchState: "active" as const, requestedScope: ["worktree:read",
          hbaseFlags ? "hbase.get_flags" : oracle ? "db.oracle.describe" : sqlserver ? "db.sqlserver.describe" : presto ? "db.presto.describe" : trino ? "db.trino.describe" : starrocks ? "db.starrocks.describe" : clickhouse ? "db.clickhouse.describe" : panwei ? "db.panweidb.describe" : maria ? "db.mariadb.describe" : stats ? "db.postgres.relation_stats" : foreignKey ? "db.postgres.foreign_key" : publicScores ? "redis.read_public_scores" : setMembers ? "redis.check_set_members"
          : hashFlags ? "redis.get_hash_flags"
          : sshTree && task.id === "T-141" ? "ssh.verify_tree"
          : health && task.id === "T-141" ? "tunnel.read_health"
          : sftpText && task.id === "T-142" ? "sftp.read_public_text"
          : sftpRelease && task.id === "T-142" ? "sftp.read_release"
          : objectPaths ? "storage.read_paths"
          : objectFields && task.id === "T-141" ? "storage.read_fields" : prefixList && task.id === "T-141" ? "storage.list_prefix" : storage ? (task.id === "T-141" ? "storage.object_size" : "storage.verify_object") : remote ? (task.id === "T-141" ? "terminal.run" : "sftp.verify_file") : hbase ? "hbase.get" : counters ? "redis.get_counters"
            : redis ? (task.id === "T-141" ? "redis.list_keys" : "redis.get") : mysqlIndexes ? "db.mysql.indexes"
            : mysql ? "db.mysql.describe" : pgIndexes ? "db.postgres.indexes" : "db.postgres.describe"],
      } : {}),
      ...(modelReview && task.id === "T-141"
        ? { agentId: deepSeek ? "DeepSeek API" : gemini ? "ACP · Gemini" : responsesReview ? "Codex" : "Claude Code",
            ...(deepSeek || gemini ? { revision: "4" } : {}),
            dispatchState: "active" as const, requestedScope: ["worktree:read", "model.request"] } : {}),
      ...(branches && task.id === "T-141" ? { dispatchState: "active" as const,
        requestedScope: ["worktree:read", "git.list_branches"] } : {}),
      ...(!branches && fixture === "run-tools" && task.id === "T-141"
        ? { dispatchState: "active" as const, requestedScope: [...(task.requestedScope ?? []), "redis.info_readonly", "viewer.read_docx", "fs.stat", "document.edit", ...(directory ? ["fs.list"] : [])] } : {}),
      ...(fixture === "frozen-run" && task.id === "T-141"
        ? { state: "failed" as const, dispatchState: "fenced" as const, failureReason: "EXIT_UNVERIFIED" } : {}),
      // The local-chat second worker is an active empty-catalog fixture.
      slotHeld: (task.state === "running" || ((localChat || navigateHeaders || discoverHeaders || publicArchive || publicWord || profileName || profileNames || sessionDirectory || stats || maria || panwei || clickhouse || starrocks || trino || presto || sqlserver || oracle || hbaseFlags || publicScores || setMembers || objectPaths) && task.id === "T-142"))
        && !((fixture === "gemini-result" || fixture === "deepseek-result") && task.id === "T-141"),
      ...(output && task.id === "T-141" ? {
        agentId: "acp-v2", requestedScope: ["worktree:read"], acpOutputPeerRef: textPeer,
        planOnly: false, revision: "4", dispatchState: "active" as const, slotHeld: false,
      } : {}),
      ...(fixture === "sub-coordinator" && task.id === "T-141" ? {
        agentId: "Codex", planOnly: false, dispatchState: "active" as const, attemptCount: 1, uiKind: "work" as const,
        requestedScope: ["worktree:read", "delegate.task", "delegate.status"],
        ...coordinatorPreview(task, coordinators),
      } : {}),
      ...(approvalDelivery && ["T-141", "T-142", "T-143"].includes(task.id) ? {
        agentId: residentAgent, attemptCount: residentHistory && task.id !== "T-141" ? 2 : 1,
        ...(residentHistory && task.id !== "T-141"
          ? { state: task.id === "T-142" ? "ready" as const : "failed" as const, uiKind: "work" as const,
              dispatchState: null, activeDispatchId: null, slotHeld: null, retryBlocked: false }
          : { state: "running" as const, uiKind: "work" as const, dispatchState: "active" as const, slotHeld: true }),
        [claudeResident ? "claudeResident" : codexResident ? "codexResident" : "acpResident"]: {
          generation: state.generation, taskId: task.id, runId: task.runId, dispatchId: task.activeDispatchId!,
          attempt: residentHistory && task.id !== "T-141" ? 2 : 1, waiting: Number(task.id === "T-141"), recorded: Number(task.id === "T-141"),
          written: task.id === "T-142" ? 2 : 0, recovered: Number(task.id === "T-142"),
          uncertain: Number(task.id === "T-143"), blocked: Number(task.id === "T-143"),
        },
      } : {}),
      ...(ptyExit && ["T-141", "T-142", "T-143"].includes(task.id) ? {
        agentId: "pty:aider", requestedScope: ["worktree:read", "pty.review"], uiKind: "work" as const,
        state: "failed" as const, dispatchState: "fenced" as const, slotHeld: false, retryBlocked: true,
        failureReason: "PTY_REVIEW_INTERRUPTED", summary: undefined,
        ptyInterruptedExit: missingExit ? undefined : {
          generation: state.generation, taskId: task.id, runId: task.runId, agentId: "pty:aider",
          dispatchId: task.activeDispatchId!, attempt: task.attemptCount,
          exitCode: task.id === "T-143" ? 9 : 0, bytes: task.id === "T-143" ? 89 : 207, writtenCount: task.id === "T-142" ? 2 : 1,
          observedAtMs: task.updatedAtMs - 2000, recoveredAtMs: task.updatedAtMs,
          report: task.id === "T-141" ? "pending" as const : task.id === "T-142" ? "accepted" as const : "failed" as const,
        },
      } : {}),
      ...(ptyReview && ["T-141", "T-142", "T-143"].includes(task.id)
        ? { agentId: "pty:aider", runId: "pty-" + task.id, requestedScope: ["worktree:read", "pty.review"],
            dispatchState: "active" as const, state: "running" as const, slotHeld: true } : {}),
      ...(textOnly && task.agentId === "acp-v2" && task.planOnly ? { acpTextPeerRef: textPeer } : {}),
      ...(recovery && ["T-141", "T-142", "T-143"].includes(task.id)
        ? { agentId: "acp-v2", state: "running" as const, uiKind: "work" as const, dispatchState: "active" as const,
          activeDispatchId: task.activeDispatchId ?? "disp-143", slotHeld: true, requestedScope: ["worktree:read"],
          acpRecovery: task.id === "T-141" ? "reconnecting" as const : task.id === "T-142" ? "reconnected" as const : "unverified" as const,
          ...(task.id === "T-142" ? backgroundResume
            ? directTree ? directTreeFixture() : { acpBackground: { reported: true, terminals: 1, toolCalls: 1, subagents: 1, other: 0 },
              ...(tree ? { acpRecoveredTree: {
                version: treeHistory ? 2 as const : 1 as const, levels: 2,
                ...(treeHistory ? { closed: {
                  originalLevels: 3, root: { reported: true, terminals: 1, toolCalls: 0, subagents: 0, other: 0 },
                  total: { reported: true, terminals: 2, toolCalls: 1, subagents: 1, other: 0 },
                } } : {}),
                root: { reported: true, terminals: 1, toolCalls: 1, subagents: 1, other: 0 },
                total: { reported: true, terminals: 2, toolCalls: 2, subagents: 2, other: 0 },
              } } : {}),
              ...(mixed ? { acpRecoveredHistory: { reported: true, terminals: 2, toolCalls: 1, subagents: 1, other: 0 } } : {}) }
            : { acpInterruption: "available" as const } : {}) } : {}),
      // The ordinary workspace-job test worker is an explicitly active synthetic task.
      ...(fixture === "workspace-job" && task.id === "T-142" ? { slotHeld: true } : {}),
      ...(fencedBackground && task.id === "T-142" ? {
        state: "failed" as const, failureReason: "EXIT_UNVERIFIED", dispatchState: "fenced" as const,
        activeDispatchId: "disp-142", slotHeld: true, retryBlocked: true, attemptCount: 1,
        createdAtMs: 1700000000000, updatedAtMs: 1700000410000, revision: "6",
        acpBackground: null, acpRecoveredHistory: undefined, acpRecoveredTree: undefined,
        acpInterruption: undefined, acpRecovery: "unverified" as const,
        acpLastBackground: {
          generation: state.generation, taskId: task.id, runId: task.runId, dispatchId: "disp-142",
          revision: "6", attempt: 1, observedAtMs: 1700000400000, disconnectedAtMs: 1700000410000,
          root: { reported: true, terminals: 2, toolCalls: 1, subagents: 3, other: 0 },
        },
      } : {}),
      ...(fixture === "acp-interrupt" && ["T-141", "T-142"].includes(task.id)
        ? { agentId: "acp-v2", state: "running" as const, uiKind: "work" as const, dispatchState: "active" as const, slotHeld: true,
            requestedScope: ["worktree:read"], acpInterruption: task.id === "T-141" ? "available" as const : "requested" as const } : {}),
      ...(fixture === "acp-background" && ["T-141", "T-142"].includes(task.id)
        ? { agentId: "acp-v2", dispatchState: "active" as const, slotHeld: true,
            acpBackground: task.id === "T-141"
              ? { reported: true, terminals: 2, toolCalls: 3, subagents: 1, other: 1 }
              : { reported: false, terminals: 0, toolCalls: 0, subagents: 0, other: 0 } } : {}),
      // The Notes read worker is an explicitly active synthetic task.
      ...(notes && task.id === "T-142" ? { slotHeld: true } : {}),
      review: task.review ?? {
        id: task.id,
        path: "src/payments/callback.ts",
        baseBlob: "blob-base-1",
        reviewedBlob: `blob-rev-${task.id}`,
        viewed: false,
        lines,
      },
    })),
    approvals: recovery || approvalDelivery || job || databaseReview || ptyReview || ptyExit || fixture === "acp-interrupt" ? []
      : structuredClone(fixture === "sub-coordinator" ? state.approvals.filter((row) => row.dispatchId !== "disp-141") : state.approvals),
    questions: recovery || approvalDelivery || job || databaseReview || ptyReview || ptyExit || fixture === "acp-interrupt" ? [] : structuredClone(state.questions),
    settings: {
      personalMail: fixture === "personal-mail",
      personalCalendar: fixture === "personal-mail" && new URLSearchParams(location.search).get("deviceCalendar") === "1",
      personalDraft: fixture === "personal-mail" && new URLSearchParams(location.search).get("drafts") !== "off",
      personalOcr: fixture === "personal-ocr",
      personalRegion: fixture === "personal-ocr",
      ownerWorkbook: fixture === "owner-workbook",
      ownerWordTable: fixture === "owner-word-table",
      ownerCsvRange: fixture === "owner-csv",
      ownerFilePair: fixture === "owner-file-pair",
      personalVoice: fixture === "private-voice",
      wslInventory: fixture === "wsl-list",
      ...(debug ? { debugCStep: true, debugCSteps: new URLSearchParams(location.search).get("series") === "1" } : language ? { publicHeader: new URLSearchParams(window.location.search).get("header") === "1",
        publicHeaders: new URLSearchParams(window.location.search).get("headers") === "1",
        headerNavigation: navigateHeaders,
        headerDiscovery: discoverHeaders,
        publicRename: new URLSearchParams(window.location.search).get("renameHeaders") === "1",
        renameDiscovery: fixture === "language-job" && new URLSearchParams(location.search).get("discoverRename") === "1",
        workspaceActions: ["lsp.definition", "lsp.references", "lsp.rename"] }
        : document ? { publicDocuments: true, publicLinks: link }
        : sessionDirectory ? { publicProfile: true, publicProfiles: true, publicDirectory: true }
        : profileNames ? { publicProfile: true, publicProfiles: true }
        : profileName ? { publicProfile: true }
        : selectedDirectory ? { selectedDirectory: true }
        : includeGraph ? { includeGraph: true }
        : publicArchive ? { publicArchive: true, publicWordTable: true, publicWorkbook: true }
        : publicWord ? { publicWordTable: true, publicWorkbook: true, workbookDifferences: true }
        : compareBook ? { publicWorkbook: true, workbookDifferences: true }
        : publicBook ? { publicWorkbook: true }
        : localChat ? { localChat: true } : notes ? { publicNotes: true } : job ? { workspaceActions: projectJob
          ? ["workspace.build_project", "workspace.test_project"] : ["workspace.build", "workspace.test"] } : {}),
      ...(databaseReview ? { objectPaths, objectFields, objectList: storage, objectSize: storage, objectVerify: storage, sshHealth: health, sshRevision: remote, sshTree: sshTree && new URLSearchParams(location.search).get("sshTree") !== "historyOnly", sftpVerify: remote, sftpText, sftpRelease, hbaseFlag: hbase || hbaseFlags, redisHashFlags: hashFlags, redisSetMembers: setMembers, redisPublicScores: publicScores, postgresMetadata: !publicScores && !setMembers && !hashFlags && !hbase && !redis && !counters && !remote && !storage, postgresIndexes: stats || foreignKey || pgIndexes || mysqlIndexes, postgresForeignKey: stats || foreignKey, postgresStats: stats,
        hbaseFlags, oracleMetadata: oracle, sqlserverMetadata: sqlserver, prestoMetadata: presto, trinoMetadata: trino, starrocksMetadata: starrocks, clickhouseMetadata: clickhouse, panweiMetadata: panwei, mariadbMetadata: maria || panwei || clickhouse || starrocks || trino || presto || sqlserver || oracle, mysqlMetadata: maria || mysql || mysqlIndexes, mysqlIndexes: maria || mysqlIndexes,
        redisKeys: redis || counters || hbase, redisFlag: redis || counters || hbase, redisCounters: counters || hbase } : {}),
      ...(ptyReview ? { ptyPresets: new URLSearchParams(location.search).has("mismatchedProgram")
        ? [ptyPreset, { ...ptyPreset, id: "codex", name: "Codex", peerRef: "b".repeat(64) }]
        : [fixture === "pty-follow" ? multiLine : ptyPreset] } : {}),
      ...(textOnly ? { acpV2Peer: {
        name: linuxWorkspace || linuxText ? "linux-example" : mac ? "wasi-example" : "offline-example", version: "1.0", peerRef: textPeer,
        ...(linuxWorkspace ? { inlineWorkspace: true as const } : {}),
        isolation: linuxWorkspace ? "linux-bwrap-workspace-v1" : linuxText ? "linux-bwrap-text-v1" : workspace ? (mac ? "macos-wasi-workspace-v1" : "windows-lpac-workspace-v1")
          : mac ? "macos-wasi-text-v1" : "windows-lpac-text-v1",
      } } : {}),
      ...(recovery ? { acpV2Peer: { name: "review-example", version: "2.1.0", peerRef: treeHistory
        ? (resident ? "ab" : "cd").repeat(32) : (tree
        ? (resident ? "4" : "5") : mixed ? (resident ? "6" : "7") : backgroundResume
        ? resident ? "a" : "b" : resident ? "e" : "f").repeat(64), activeResume: true,
        ...(tree ? { backgroundTreeResume: true as const } : {}),
        ...(treeHistory ? { backgroundTreeHistoryResume: true as const } : {}),
        ...(mixed ? { backgroundHistoryResume: true as const } : {}),
        ...(resident ? { residentResume: true as const } : {}), ...(backgroundResume ? { backgroundResume: true as const } : {}) } } : {}),
      ...(fixture === "acp-peer" || fixture === "acp-background" || fixture === "acp-interrupt" ? { acpV2Peer: { name: "review-example", version: "2.1.0", peerRef: "c".repeat(64) } } : {}),
      maxConcurrentSlots: state.maxConcurrentSlots,
      slotReview: stubSlotReview(state),
      activeSlots,
    },
  };
  if (fixture === "task-flow") subscribeTaskFlow(snapshot);
  if (fixture === "feed-links") subscribeFeedLinks(snapshot);
  if (fixture === "history-index") subscribeComparisonFixture(state, snapshot);
  if (fixture === "gemini-plan") subscribeGeminiPlan(snapshot);
  if (fixture === "calculator-rates") subscribeCalculatorExample(snapshot);
  if (fixture === "module-activation") subscribeModuleExample(state, snapshot);
  if (fixture === "task-notice") subscribeTaskNotice(state, snapshot);
  if (fixture === "task-copy") subscribeTaskCopy(snapshot);
  if (fixture === "serial-list") subscribeSerialFixture(state, snapshot);
  if (fixture === "interface-summary") subscribeInterfaceFixture(state, snapshot);
  if (fixture === "sqlite-receipts") subscribeSqliteReceipts(state, snapshot);
  if (directory && new URLSearchParams(location.search).has("access")) subscribeDirectoryLimit(state, snapshot);
  return snapshot;
}

export function directoryFixture(params: Record<string, unknown>, requestId: string, owner?: { generation: string }) {
  const query = new URLSearchParams(window.location.search);
  const review = "c".repeat(64);
  const path = params.path;
  const offset = params.offset ?? 0;
  if (query.get("fleetFixture") !== "run-tools" || query.get("directory") !== "1"
    || !authorizeDirectoryFixture(owner, path)
    || params.dispatchId !== "disp-141" || params.runId !== "run-billing-1" || params.taskId !== "T-141"
    || (path !== "." && path !== "docs" && path !== "empty")
    || (offset !== 0 && (offset !== 32 || path !== "." || params.review !== review))) {
    return { ok: false, requestId, error: { code: "TOOL_UNAVAILABLE", retryable: false, messageKey: "orch.error.previewOnly" } };
  }
  const entries = path === "." ? [
    { kind: "directory", name: "docs" },
    ...Array.from({ length: 33 }, (_, i) => ({ name: "sample-" + String(i).padStart(2, "0") + ".md", kind: "regular-file" })),
  ] : path === "docs" ? [{ name: "report.md", kind: "regular-file" }] : [];
  return { ok: true, requestId, seq: "10", result: {
    action: "fs.list", runId: params.runId, taskId: params.taskId, dispatchId: params.dispatchId, path, offset,
    review, ...directoryPageFixture(owner, entries, offset),
  } };
}

function directTreeFixture() {
  const direct = { reported: true, terminals: 1, toolCalls: 1, subagents: 0, other: 0 };
  return {
    acpBackground: direct,
    acpRecoveredTree: {
      version: 3 as const, levels: 0, root: direct, total: direct,
      closed: {
        originalLevels: 3, root: { ...direct, toolCalls: 0, subagents: 1 },
        total: { ...direct, terminals: 3, toolCalls: 2, subagents: 3 },
      },
    },
  };
}
