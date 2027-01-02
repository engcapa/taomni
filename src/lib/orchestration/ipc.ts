/**
 * Typed desktop IPC client for `taomni.orchestration.contract.v1` (§3.2, §9.1).
 */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { currentWindowLabel } from "../windowLabel";
import { useAppStore } from "../../stores/appStore";

export const ORCHESTRATION_PROTOCOL_V1 = "taomni.orchestration.contract.v1" as const;

export interface OrchestrationError {
  code: string;
  retryable: boolean;
  messageKey: string;
  details?: Record<string, unknown>;
}

export interface OrchestrationResponse<T = Record<string, unknown>> {
  ok: boolean;
  requestId: string;
  seq?: string;
  result?: T;
  error?: OrchestrationError;
  next?: string;
}

export interface OrchestrationRun {
  mobileHandover?: { id: string; targetDir: string; state: string; expires: number; direction?: "desktop" | "mobile"; deviceId?: string } | null;
  id: string;
  projectId: string;
  baseRef: string;
  objective: string;
  leadAgent: string;
  policyVersion: string;
  state: "active" | "frozen" | "settled" | "archived";
  createdAtMs: number;
}

export interface OrchestrationTask {
  id: string;
  runId: string;
  parentTaskId?: string | null;
  dispatchGate?: import("./dispatchGate").DispatchGate | null;
  title: string;
  agentId: string;
  branch: string;
  state:
    | "pending"
    | "ready"
    | "running"
    | "waiting_input"
    | "blocked_dependency"
    | "completed"
    | "failed"
    | "circuit_broken"
    | "cancelled";
  activeDispatchId?: string | null;
  delegatePlan?: import("./delegatePlan").DelegatePlan;
  subCoordinator?: import("./subCoordinator").SubCoordinator;
  coordinatorHistory?: import("./subCoordinator").CoordinatorHistory;
  additionalCoordinator?: import("./subCoordinator").SubCoordinator;
  alternateCoordinator?: import("./subCoordinator").AlternateCoordinator;
  acpTextPeerRef?: string | null;
  acpOutputPeerRef?: string;
  ptyInterruptedExit?: import("./ptyInterruptedExit").PtyInterruptedExit;
  acpResident?: import("./acpResident").ResidentDelivery;
  codexResident?: import("./acpResident").ResidentDelivery;
  claudeResident?: import("./acpResident").ResidentDelivery;
  acpRecovery?: "reconnecting" | "reconnected" | "unverified";
  acpInterruption?: "available" | "requested" | "sent" | "stopped" | "idle" | "unconfirmed";
  acpLastBackground?: {
    generation: string;
    taskId: string;
    runId: string;
    dispatchId: string;
    attempt: number;
    revision: string;
    observedAtMs: number;
    disconnectedAtMs: number;
    root: NonNullable<OrchestrationTask["acpBackground"]>;
  };
  acpRecoveredTree?: import("./acpControl").AcpTreeSummary;
  acpRecoveredHistory?: OrchestrationTask["acpBackground"];
  acpBackground?: {
    reported: boolean;
    terminals: number;
    toolCalls: number;
    subagents: number;
    other: number;
  } | null;
  attemptCount: number;
  retryFailureStreak: number;
  failureReason?: string | null;
  progressNote?: string | null;
  revision: string;
  createdAtMs: number;
  updatedAtMs: number;
  /** Optional UI projection metadata */
  uiKind?: "approve" | "ask" | "handoff" | "unknown" | "work" | "done" | "dependency";
  summary?: string;
  review?: {
    id: string;
    path: string;
    oldPath?: string | null;
    baseCommit?: string | null;
    baseBlob?: string | null;
    reviewedBlob?: string | null;
    viewed?: boolean;
    lines: { line: number; baseLine?: number | null; kind: "add" | "del" | "ctx"; text: string }[];
  };
  /** Disjoint normalized channels. Only single-day usage may carry observedAtMs. */
  usage?: { input: number; cached: number; cacheWrite: number; output: number; nanoUsd?: string; observedAtMs?: number };
  operationId?: string | null;
  retryBlocked?: boolean;
  planOnly?: boolean;
  openRaceId?: string | null;
  raceDispatchId?: string | null;
  raceSelection?: import("./raceHistory").RaceSelectionRecord;
  raceArtifact?: import("./raceArtifact").RaceArtifactRecord;
  handoffSource?: boolean;
  handoffTarget?: boolean;
  feedLinks?: import("./feedLinks").FeedLinks;
  flow?: import("./taskFlow").TaskFlow;
  handoff?: {
    handoffId?: string;
    sourceTaskId?: string;
    deliveryId?: string | null;
    recipient: string;
    deliveryState?: string;
    fields: string[];
    omittedCount?: number;
  } | null;
  baseCommit?: string | null;
  dependsOn?: string[];
  requestedScope?: string[];
  slotHeld?: boolean | null;
  dispatchState?: string | null;
}

export interface OrchestrationApproval {
  id: string;
  runId: string;
  taskId: string;
  dispatchId: string;
  targetId: string;
  revision: string;
  state: "open" | "allowed" | "denied" | "expired";
  personOnly: boolean;
  ownerLabel: string;
  ownerRevision: number;
  expiresAtMs?: number | null;
  preview: Record<string, unknown>;
  previewHash: string;
  decision?: string | null;
  reason?: string | null;
  createdAtMs: number;
}

export interface OrchestrationQuestion {
  id: string;
  dispatchId: string;
  taskId?: string;
  body: string;
  allowedResponders: string[];
  deadlineAtMs?: number | null;
  answerBody?: string | null;
  status: "open" | "answered" | "cancelled";
  revision: string;
  createdAtMs: number;
}

export interface OrchestrationSubscriptionSnapshot {
  subscriptionId: string;
  annotations?: import("../../stores/orchestrationStore").DiffAnnotation[];
  capabilities?: string[];
  windowLabel?: string;
  generation: string;
  watermarkSeq: string;
  runs: OrchestrationRun[];
  tasks: OrchestrationTask[];
  approvals: OrchestrationApproval[];
  questions: OrchestrationQuestion[];
  settings: {
    localChat?: boolean;
    publicDocuments?: boolean;
    publicLinks?: boolean;
    publicHeader?: boolean;
    publicHeaders?: boolean;
    headerNavigation?: boolean;
    headerDiscovery?: boolean;
    publicRename?: boolean;
    renameDiscovery?: boolean;
    debugCStep?: boolean;
    debugCSteps?: boolean;
    workspaceActions?: string[];
    publicProfile?: boolean;
    publicProfiles?: boolean;
    publicDirectory?: boolean;
    publicWordTable?: boolean;
    selectedDirectory?: boolean;
    includeGraph?: boolean;
    publicArchive?: boolean;
    workbookDifferences?: boolean;
    publicWorkbook?: boolean;
    publicNotes?: boolean;
    personalMail?: boolean;
    personalDraft?: boolean;
    personalCalendar?: boolean;
    personalOcr?: boolean;
    personalRegion?: boolean;
    ownerWorkbook?: boolean;
    ownerWordTable?: boolean;
    ownerCsvRange?: boolean;
    ownerFilePair?: boolean;
    personalVoice?: boolean;
    wslInventory?: boolean;
    serialInventory?: boolean;
    interfaceSummary?: boolean;
    sshHealth?: boolean;
    sshRevision?: boolean;
    sshTree?: boolean;
    objectList?: boolean;
    objectSize?: boolean;
    objectFields?: boolean;
    objectPaths?: boolean;
    objectVerify?: boolean;
    sftpVerify?: boolean;
    sftpText?: boolean;
    sftpRelease?: boolean;
    postgresMetadata?: boolean;
    postgresIndexes?: boolean;
    postgresForeignKey?: boolean;
    postgresStats?: boolean;
    mysqlMetadata?: boolean;
    mariadbMetadata?: boolean;
    panweiMetadata?: boolean;
    clickhouseMetadata?: boolean;
    starrocksMetadata?: boolean;
    trinoMetadata?: boolean;
    prestoMetadata?: boolean;
    sqlserverMetadata?: boolean;
    oracleMetadata?: boolean;
    mysqlIndexes?: boolean;
    hbaseFlag?: boolean;
    hbaseFlags?: boolean;
    redisKeys?: boolean;
    redisFlag?: boolean;
    redisCounters?: boolean;
    redisHashFlags?: boolean;
    redisSetMembers?: boolean;
    redisPublicScores?: boolean;
    ptyPresets?: import("./ptyReview").PtyPreset[];
    acpV2Peer?: import("./acpPeer").AcpPeer | null;
    slotReview?: unknown;
    maxConcurrentSlots: number;
    activeSlots: number;
  };
}

export interface AutomationTrigger {
  id: string;
  kind: string;
  projectId: string;
  schedule: string;
  timezone: string;
  enabled: boolean;
  objective: string;
  budgetScopeKey: string | null;
  blockedReason: string | null;
  credentialRequirementPending: boolean;
  credentialReviewRequired: boolean;
}

function nextRequestId(prefix: string): string {
  return `${prefix}-${crypto.randomUUID()}`;
}

export async function orchestrationRequest<T = Record<string, unknown>>(
  command: string,
  params: Record<string, unknown> = {},
  requestId?: string,
): Promise<OrchestrationResponse<T>> {
  return invoke<OrchestrationResponse<T>>("orchestration_request", {
    request: {
      protocol: ORCHESTRATION_PROTOCOL_V1,
      requestId: requestId ?? nextRequestId(command.replace(/\./g, "-")),
      command,
      params,
    },
  }).catch((err: unknown) => ({ ok: false, requestId: requestId ?? "", error: { code: "IPC", retryable: true, messageKey: String(err) } }));
}

export async function orchestrationSubscribe(): Promise<OrchestrationSubscriptionSnapshot> {
  try {
    return await invoke<OrchestrationSubscriptionSnapshot>("orchestration_subscribe");
  } catch (error) {
    // Subscription errors arrive as serialized failures. Never display native
    // diagnostics, paths or arbitrary translated keys from that payload.
    const raw = error instanceof Error ? error.message : error;
    if (raw === "IPC unavailable" || raw === "offline") {
      throw new Error("orch.error.ipcUnavailable");
    }
    if (typeof raw !== "string" || !raw.trimStart().startsWith("{")) {
      throw new Error("orch.error.runtimeUnavailable");
    }
    let failure: Partial<OrchestrationError> | undefined;
    try {
      failure = JSON.parse(raw) as OrchestrationError;
    } catch {
      throw new Error("orch.error.runtimeUnavailable");
    }
    if (failure?.code === "RUNTIME_UNAVAILABLE" && failure.retryable === false
      && (failure.messageKey === "orch.error.windowsProfileReview" || failure.messageKey === "orch.error.writerBusy")) {
      throw new Error(failure.messageKey);
    }
    throw new Error("orch.error.runtimeUnavailable");
  }
}

export interface UsageDailyBucket {
  date: string;
  nonCachedInput: number;
  cacheRead: number;
  cacheWrite: number;
  output: number;
  reasoning: number;
  totalTokens: number;
  estimatedNanoUsd: string;
}

export interface UsageModelBreakdown {
  model: string;
  records: number;
  totalTokens?: number;
  estimatedNanoUsd?: string;
  estimatedDisplayUsd?: string;
  pricingGaps?: number;
  /** Older Core reports used these aliases, without per-model pricing evidence. */
  tokens?: number;
  estimatedUsd?: string;
}

export interface UsageSummaryReport {
  calendar?: import("./usageCalendar").UsageCalendar;
  dispatchAttribution?: import("./usageCalendar").DispatchAttribution;
  estimatedRecords?: number;
  reportedRecords?: number;
  fallbackRecords?: number;
  totalCacheWriteOneHour?: number;
  messagesCoverage?: import("./usageMessages").MessagesCoverage;
  totalCacheWriteUnclassified?: number;
  cacheWriteConflictRecords?: number;
  cacheWritePriceGapRecords?: number;
  messagesPriceGapRecords?: number;
  responsesPriceGapRecords?: number;
  timezoneOffsetMinutes: number;
  pricingVersion: string;
  pricingStale: boolean;
  pricingUnverified?: boolean;
  totalNonCachedInput: number;
  totalCacheRead: number;
  totalCacheWrite: number;
  totalOutput: number;
  totalReasoning: number;
  totalTokens: number;
  knownEstimatedNanoUsd: string;
  knownEstimatedDisplayUsd: string;
  knownReportedNanoUsd: string;
  knownReportedDisplayUsd: string;
  pricingGapCount: number;
  ambiguousCount: number;
  codexBaselines?: number;
  codexConflicts?: number;
  codexSnapshots?: number;
  advisorRecordCount: number;
  dailyBuckets: UsageDailyBucket[];
  byModel: UsageModelBreakdown[];
  bySource: { source: string; records: number; totalTokens: number }[];
}

export async function orchestrationUnsubscribe(subscriptionId: string): Promise<boolean> {
  return invoke<boolean>("orchestration_unsubscribe", { subscriptionId });
}

export async function orchestrationListenEvents(
  onEvent: (payload: { generation?: string; seq?: string; resync?: boolean; eventType?: string }) => void,
): Promise<() => void> {
  try {
    // Tauri's default Any listener also receives other windows' targeted
    // notices. Bind to this webview when the runtime exposes its label.
    const label = currentWindowLabel();
    const unlisten = await listen<unknown>("orchestration:event", (ev) => {
      if (typeof ev.payload === "string") {
        onEvent({ seq: ev.payload });
      } else if (ev.payload && typeof ev.payload === "object") {
        onEvent(ev.payload as { generation?: string; seq?: string; resync?: boolean; eventType?: string });
      }
    }, label ? { target: label } : undefined);
    return unlisten;
  } catch {
    return () => {};
  }
}

export interface P3FeatureSwitches {
  sshEnvEnabled: boolean;
  imBotEnabled: boolean;
  externalMcpEnabled: boolean;
}

export interface P3SshEnvironment {
  envId: string;
  host: string;
  port: number;
  restrictedAccount: string;
  hostFingerprint: string;
  worktreeRoot: string;
  credentialVaultRef?: string | null;
  remoteExecutorPath?: string;
  remoteExecutorContract?: string;
  frozen: boolean;
  freezeReason?: string | null;
}

export interface P3ImPolicy {
  id: string;
  platform: string;
  allowedChannels: string[];
  allowedSenders: string[];
  approvalSenders: string[];
  allowedTemplates: string[];
  templateRepos: Record<string, string>;
  forwardBodyAndAttachments: boolean;
  enabled: boolean;
}

export interface P3ExternalMcpGrant {
  grantId: string;
  subject: string;
  mode: "read_only" | "supervised";
  resourceScope: {
    allowedRunIds: string[];
    allowedProjectRoots: string[];
  };
  expiresAtMs: number;
  revokedAtMs?: number | null;
  active: boolean;
}

export interface P3ExternalMcpStatus {
  enabled: boolean;
  running: boolean;
  address: string | null;
}

export interface MobileDeviceCapabilities {
  observe: boolean;
  reply: boolean;
  approve: boolean;
  operate: boolean;
}

export interface MobilePairedDevice {
  id: string;
  label: string;
  last_seen?: number;
  capabilities?: MobileDeviceCapabilities;
  person_verified_at?: number | null;
}

export interface MobileStatusSummary {
  enabled: boolean;
  address: string | null;
  devices: MobilePairedDevice[];
}

export async function mobileListStatus(): Promise<MobileStatusSummary> {
  const value = await invoke<Omit<MobileStatusSummary, "devices"> & {
    devices: (MobilePairedDevice & { device_id?: string })[];
  }>("mobile_status");
  const devices = Array.isArray(value.devices) ? value.devices.map((device) => ({
    ...device, id: device.device_id ?? device.id,
  })).filter((device) => Boolean(device.id)) : [];
  return { ...value, devices };
}

export async function mobileSetDeviceCapabilities(
  deviceId: string,
  capabilities: MobileDeviceCapabilities,
): Promise<MobileDeviceCapabilities> {
  return invoke<MobileDeviceCapabilities>("mobile_device_set_capabilities", {
    deviceId,
    capabilities,
  });
}

export async function mobileBeginPersonVerify(
  deviceId: string,
): Promise<{ device_id: string; challenge_code: string; expires_in_secs: number }> {
  return invoke<{ device_id: string; challenge_code: string; expires_in_secs: number }>(
    "mobile_device_begin_person_verify",
    { deviceId },
  );
}

export async function mobileVerifyPerson(
  deviceId: string,
  challengeCode: string,
): Promise<boolean> {
  return invoke<boolean>("mobile_device_verify_person", { deviceId, challengeCode });
}

export interface OpenFleetFeedOptions {
  profile?: string;
  runId?: string;
  taskId?: string;
}

/** Unified entry point replacing all legacy `showAgentsComingSoon` call sites (§9.1). */
export function openFleetFeed(options?: OpenFleetFeedOptions): void {
  const app = useAppStore.getState();
  app.setActiveSideTab("agents");
  app.setSidebarCollapsed(false);
  if (typeof window !== "undefined" && (options?.runId || options?.taskId)) {
    window.dispatchEvent(
      new CustomEvent("taomni:fleet-feed-select", { detail: options }),
    );
  }
}

/** Metadata-only projection for domain.execute/fs.stat. Decimal strings preserve exact integers. */
export interface OrchestrationFileStatProjection {
  action: "fs.stat";
  runId: string;
  taskId: string;
  dispatchId: string;
  kind: "regular-file";
  sizeBytes: string;
  modifiedAtUnixMs: string;
}
