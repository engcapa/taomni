import { deepSeekAccount, deepSeekView } from "./orchestrationDeepSeek";
import { isolationTargetOS } from "../../lib/orchestration/isolationReport";
import { catalogFixture } from "./catalogFixture";
import { ptyCaptureSample } from "./orchestrationPtyCapture";
import { geminiPlanPreview } from "./orchestrationGeminiPlan";
import { accountEvidenceFixture } from "./orchestrationAccountEvidence";

export function accountCommand(args: Record<string, unknown>, generation: string) {
  const sample = accountFixture(args, generation);
  const request = args.request as Record<string, unknown>;
  return "evidence" in request ? accountEvidenceFixture(request, sample) : sample;
}

// Explicit browser projection. An account change needs a native writer and
// provisioned signatures. Never fabricate a successful change in preview.
export function accountFixture(args: Record<string, unknown>, generation: string) {
  const request = args.request as Record<string, unknown> | undefined;
  const mode = new URLSearchParams(window.location.search).get("fleetFixture");
  if (mode === "deepseek-review" || mode === "deepseek-result") return deepSeekAccount(request, generation);
  if ((mode === "gemini-review" || mode === "gemini-result") && request?.generation === generation
    && request.provider === "google-gemini" && Object.keys(request).length === 2) {
    const quota = new URLSearchParams(location.search).get("googleLimit");
    const held = quota === "waiting" || quota === "review" || quota === "reading" || quota === "early";
    const limit = {
      phase: quota === "early" ? "review" : quota, source: "generateContent", revision: crypto.randomUUID(),
      cause: quota === "reading" ? "unknown" : "resourceQuota",
      observedAtMs: Date.now() - 60000, expiresAtMs: null,
      retryAtMs: quota === "reading" ? null : quota === "review" ? Date.now() - 1000 : Date.now() + 120000,
    };
    return { generation, provider: request.provider, unavailable: 0, requiresSelection: false, review: "a".repeat(64),
      items: [{ slotRef: "c".repeat(64), accountAlias: "b".repeat(16), instanceAlias: "a".repeat(16),
        credentialGeneration: "1", active: held, modelBroker: true, ...(held ? { limit } : {}),
        ceiling: { requestNanoUsd: "20000000", requests: 1, totalNanoUsd: "20000000" } }] };
  }
  if ((mode !== "account-review" && mode !== "account-rotation" && mode !== "account-limits")
    || request?.generation !== generation || request.activate !== undefined || request.rotate !== undefined || request.recheck !== undefined
    || !["claude-code", "codex"].includes(String(request.provider))) {
    throw new Error("Native account review required");
  }
  const provider = request.provider;
  const items = ["a", "b"].map((digit, i) => ({
    slotRef: digit.repeat(64),
    accountAlias: digit.repeat(16),
    instanceAlias: String(i + 1).repeat(16),
    credentialGeneration: String(i + 3),
    active: i === 0,
    modelBroker: i === 1,
    ceiling: i === 1 ? { requestNanoUsd: "250000000", requests: 3, totalNanoUsd: "750000000" } : null,
  }));
  if (mode === "account-limits") {
    const outage = new URLSearchParams(window.location.search).get("outage");
    const armed = provider === "codex" && !outage;
    const observedAtMs = Date.now() - 60000;
    const source = provider === "codex" ? "responses" : "messages";
    const serviceStatus = outage === "wrong" || provider === "claude-code" ? 529 : 503;
    const limit = {
      source, phase: armed ? "armed" : outage === "waiting" ? "waiting" : "review",
      cause: armed || (outage && outage !== "quota") ? "unknown" : "quota",
      ...(outage ? { outage: { status: serviceStatus, seenAtMs: observedAtMs } } : {}),
      observedAtMs, retryAtMs: outage === "waiting" || outage === "early" ? Date.now() + 120000 : null,
      expiresAtMs: armed ? Date.now() + 220000 : null, revision: crypto.randomUUID(),
    };
    return { generation, provider, review: "c".repeat(64), unavailable: 0, requiresSelection: false,
      items: [
        { ...items[0], modelBroker: true, limit },
        { ...items[1], limit: { ...limit, phase: "waiting", cause: "rate",
          retryAtMs: Date.now() + 60000, expiresAtMs: null, revision: crypto.randomUUID() } },
      ] };
  }
  if (mode === "account-rotation" && new URLSearchParams(window.location.search).has("nextWindow")) {
    const next = { slotRef: "f".repeat(64), credentialGeneration: "4",
      startsAtMs: Date.UTC(2098, 0, 1), expiresAtMs: Date.UTC(2099, 0, 1) };
    const scheduled = provider === "codex";
    const sequence = new URLSearchParams(window.location.search).get("windowSeries");
    const windows = [next, ...Array.from({ length: sequence === "full" ? 6 : 2 }, (_, i) => ({
      slotRef: String(i + 1).repeat(64), credentialGeneration: String(i + 5),
      startsAtMs: Date.UTC(2099 + i, 0, 1) + (sequence === "gap" ? 1 : 0), expiresAtMs: Date.UTC(2100 + i, 0, 1),
    }))];
    return { generation, provider, review: (scheduled ? "d" : "c").repeat(64),
      unavailable: 0, requiresSelection: false, items: [items[0]],
      rotation: scheduled ? { slotRef: next.slotRef, credentialGeneration: next.credentialGeneration,
        atMs: next.startsAtMs, available: false,
        accountAlias: items[0].accountAlias, nextWindow: next,
        ...(sequence ? { series: { approvedAtMs: Date.UTC(2019, 0, 1), windows, verified: sequence !== "changed" } } : {}),
      } : null,
      ...(!scheduled ? { nextWindows: [next], ...(sequence ? { windowSeries: windows } : {}) } : {}) };
  }
  if (mode === "account-rotation") {
    const atMs = 4102444800000;
    const planned = provider === "codex";
    const replacement = { ...items[0], slotRef: items[1].slotRef, active: false, credentialGeneration: "4" };
    return { generation, provider, review: "c".repeat(64), unavailable: 0, requiresSelection: false,
      items: [items[0], { ...replacement, ...(planned ? {} : { rotateAtMs: atMs }) }],
      rotation: planned ? { atMs, slotRef: replacement.slotRef, available: true,
        credentialGeneration: replacement.credentialGeneration, accountAlias: replacement.accountAlias } : null };
  }
  return { generation, provider, review: "c".repeat(64), unavailable: 1,
    requiresSelection: provider === "codex", items: provider === "codex" ? [] : items };
}

export function modelFixture(args: Record<string, unknown>, generation: string) {
  const request = args.request as Record<string, unknown> | undefined;
  const mode = new URLSearchParams(window.location.search).get("fleetFixture");
  const codex = mode === "responses-review";
  const buffered = codex && new URLSearchParams(location.search).get("responsesJson") === "1";
  if ((!codex && mode !== "account-limits" && mode !== "model-review" && mode !== "model-exercise")
    || request?.generation !== generation || request.dispatchId !== "disp-141" || request.answer !== undefined) {
    throw new Error("Native model approval required");
  }
  const model = codex ? "gpt-example" : "claude-example";
  return {
    availabilityCheck: mode === "account-limits", previewOnly: true,
    ...(buffered ? { codexTransport: "bufferedJson", responseStream: false, verifiedBytes: 0,
      ...(new URLSearchParams(location.search).get("practice") === "1" ? { exercise: true } : {}) }
      : { exercise: mode === "model-exercise" }),
    generation, dispatchId: "disp-141", taskId: "T-141",
    status: "pending", operationId: "10000000-0000-4000-8000-000000000000", review: "a".repeat(64),
    ceiling: buffered ? { requestNanoUsd: "250000000", requests: 1, totalNanoUsd: "250000000" }
      : { requestNanoUsd: "250000000", requests: 3, totalNanoUsd: "750000000" },
    model, accountAlias: "b".repeat(16), provider: codex ? "codex" : "claude-code",
    endpoint: codex ? "https://api.openai.com/v1/responses" : "https://api.anthropic.com/v1/messages",
    expiresAtMs: Date.now() + 120000, route: { mode: "settings" }, beta: null,
    body: JSON.stringify(codex ? { model, stream: !buffered, store: false, max_output_tokens: 256,
      input: [{ type: "message", role: "user", content: [{ type: "input_text", text: "Disposable Codex request" }] }],
      tools: [], tool_choice: "none", parallel_tool_calls: false } : { model, max_tokens: 128, messages: [{ role: "user", content: "Disposable QA request" }] }),
  };
}

// Deliberately incomplete. Browser preview must never certify OS isolation.
export function isolationFixture(command: string, requestId: string) {
  const params = new URLSearchParams(window.location.search);
  const mode = params.get("fleetFixture");
  const platform = mode === "catalog-review" ? params.get("probeTarget") ?? ""
    : mode === "lpac-review" ? "windows-x86_64" : mode === "sandbox-review" ? "macos" : "";
  const os = isolationTargetOS(platform);
  if (mode === "pty-review" || mode === "pty-follow" || (mode === "catalog-review" && (!os || command !== "platform.probe"))) {
    return catalogFixture(command, requestId);
  }
  if (!platform) return;
  const passive = { platform, processTreeControl: "unverified", filesystemSandbox: "unverified", networkIsolation: "unverified" };
  if (os === "linux") return { ok: true, requestId, result: { probe: { ...passive, evidenceVersion: "probe.v2" } } };
  const mac = os === "macos" || mode === "sandbox-review";
  const kind = mac ? "macos.app-sandbox.v1" : "windows.lpac.v1";
  if (command === "agent.catalog") return { ok: true, requestId, result: { agents: [{
    id: "claude-code", name: "Claude Code", tier: "tier1", transport: "stream_json",
    support: "supported", executionBoundary: "managed_prerequisites",
  }] } };
  if (command === "platform.probe") return { ok: true, requestId, result: {
    probe: { ...passive, evidenceVersion: kind },
    helper: { kind, ...(mac ? { processGroup: false, sandbox: false } : { job: false, restrictedToken: false }),
      allowedRead: false,
      deniedRead: false, deniedWrite: false, deniedLoopback: false, cleaned: false, complete: false },
  } };
}

export const ptyPreset = { id: "aider", name: "Aider", version: "1.0-demo", peerRef: "a".repeat(64) };

export const ptyMultiple = { ...ptyPreset, peerRef: "d".repeat(64), maxInputs: 3 };

export function ptyViewportFixture() {
  if (new URLSearchParams(window.location.search).get("viewport") !== "1") return undefined;
  const rows = Array<string>(32).fill("");
  rows[0] = "Public result";
  rows[2] = "   Ready for the next message";
  return { rows, columns: 120 as const, cursorRow: 4, cursorColumn: 2, cursorVisible: true, alternate: true };
}

function shellFixture(follow: boolean) {
  if (new URLSearchParams(window.location.search).get("shellHint") !== "1") return {};
  return { shellHint: { phase: follow ? "outputStart" : "commandEnd", ordinal: follow ? 2 : 1 } };
}

export function ptyFixture(args: Record<string, unknown>, generation: string) {
  const request = args.request as Record<string, unknown> | undefined;
  const fixture = new URLSearchParams(window.location.search).get("fleetFixture");
  if ((fixture === "pty-review" || fixture === "pty-follow") && request && "verifyProgram" in request) {
    const selected = fixture === "pty-review" ? ptyPreset : ptyMultiple;
    const { id, version, peerRef } = selected;
    const program = request.verifyProgram as Record<string, unknown>;
    if (Object.keys(request).length !== 3 || request.generation !== generation || !program
      || typeof request.subscriptionId !== "string" || !request.subscriptionId.startsWith("sub-browser-")
      || Object.keys(program).length !== 3 || program.id !== id || program.version !== version || program.peerRef !== peerRef) {
      throw new Error("Invalid preset request");
    }
    const scenario = new URLSearchParams(window.location.search).get("program");
    const status = scenario === "workerMismatch" || scenario === "cliMismatch" ? scenario : "matched";
    return { generation, subscriptionId: request.subscriptionId, id, version, peerRef, status };
  }
  if (fixture === "pty-follow" && request?.generation === generation && request.answer === undefined
    && request.taskId === "T-141" && request.dispatchId === "disp-141") {
    const capture = new URLSearchParams(window.location.search).get("capture");
    if (capture !== null && ptyViewportFixture() && !request.propose) {
      return ptyCaptureSample(request, generation, ptyMultiple, ptyViewportFixture(), capture);
    }
    if (request.capture !== undefined) throw new Error("No terminal capture");
    const proposal = request.propose as { review: string; prompt: string } | undefined;
    if (proposal && proposal.review !== "c".repeat(64)) throw new Error("A native PTY is required");
    return {
      generation, taskId: request.taskId, dispatchId: request.dispatchId, agentId: "pty:aider",
      peerRef: ptyMultiple.peerRef, maxInputs: ptyMultiple.maxInputs, version: ptyMultiple.version,
      status: "written", review: (proposal ? "e" : "c").repeat(64), text: "First answer ready for review",
      ...shellFixture(true),
      expiresAtMs: Date.now() + 60000, bytes: 345, hints: 3, truncated: false, written: true, writtenCount: 1,
      canPropose: !proposal, canSend: !!proposal, prompt: proposal?.prompt ?? null, exitCode: null,
      canAccept: false, turnNano: "250000", viewport: ptyViewportFixture(),
    };
  }
  const written = request?.taskId === "T-143" && request.dispatchId === "disp-143";
  const exited = written || (request?.taskId === "T-142" && request.dispatchId === "disp-142");
  if (fixture !== "pty-review" || request?.capture !== undefined || request?.propose !== undefined
    || request?.generation !== generation || request.answer !== undefined
    || (!exited && (request.taskId !== "T-141" || request.dispatchId !== "disp-141"))) {
    throw new Error("A native PTY is required");
  }
  return {
    generation, taskId: request.taskId, dispatchId: request.dispatchId, agentId: "pty:aider",
    peerRef: ptyPreset.peerRef, maxInputs: 1, writtenCount: written ? 1 : 0, turnNano: null, canPropose: false,
    version: ptyPreset.version, status: exited ? "exited" : "waiting", review: "c".repeat(64),
    ...shellFixture(false),
    expiresAtMs: Date.now() + 60000, bytes: 123, hints: 1, truncated: false,
    text: written ? "Disposable analysis ready for manual review"
      : exited ? "Fixture stopped without accepting input" : "Disposable PTY output · ready for review",
    written, exitCode: written ? 0 : exited ? 2 : null, canSend: !exited, canAccept: written,
    prompt: exited ? null : "Explain the public example",
  };
}

export function acpControlFixture(args: Record<string, unknown>, generation: string) {
  const request = args.request as Record<string, unknown> | undefined;
  const params = new URLSearchParams(window.location.search);
  if (params.get("fleetFixture") === "acp-recovery" && params.get("backgroundResume") === "1"
    && params.get("backgroundTreeResume") === "1" && params.get("backgroundHistoryResume") !== "1"
    && request?.generation === generation && request.taskId === "T-142" && request.dispatchId === "disp-142"
    && request.answer === undefined && request.foreground === undefined) {
    const treeHistory = params.get("backgroundTreeHistoryResume") === "1";
    if (treeHistory && params.get("retiredChildren") === "1") {
      const direct = [
        { ordinal: 1, kind: "terminal", parent: 0, mode: "ready" },
        { ordinal: 2, kind: "toolCall", parent: 0, mode: "ready" },
      ];
      return { generation, taskId: request.taskId, dispatchId: request.dispatchId, status: "available",
        review: crypto.randomUUID(), expiresAtMs: Date.now() + 60_000,
        tree: {
          version: params.get("badTree") === "1" ? 2 : 3,
          nodes: direct,
          closed: {
            originalLevels: 3, root: { reported: true, terminals: 1, toolCalls: 0, subagents: 1, other: 0 },
            total: { reported: true, terminals: params.get("badArchive") === "1" ? 2 : 3, toolCalls: 2, subagents: 3, other: 0 },
          },
        },
        items: direct.map(({ ordinal, kind, parent }) => ({ ordinal, kind, parent, attempted: false })),
      };
    }
    const nodes = [
      { ordinal: 1, kind: "terminal", parent: 0, mode: "ready" },
      { ordinal: 2, kind: "toolCall", parent: 0, mode: "ready" },
      { ordinal: 3, kind: "subagent", parent: 0, mode: "ready" },
      { ordinal: 4, kind: "subagent", parent: 3, mode: "waiting" },
      { ordinal: 5, kind: "terminal", parent: params.get("badTree") === "1" ? 1 : 4, mode: "ready" },
      { ordinal: 6, kind: "toolCall", parent: 4, mode: "ready" },
    ];
    return { generation, taskId: request.taskId, dispatchId: request.dispatchId, status: "available",
      review: crypto.randomUUID(), expiresAtMs: Date.now() + 60_000, tree: treeHistory ? {
        version: 2, nodes, closed: {
          originalLevels: 3, root: { reported: true, terminals: 1, toolCalls: 0, subagents: 0, other: 0 },
          total: { reported: true, terminals: params.get("badArchive") === "1" ? 1 : 2, toolCalls: 1, subagents: 1, other: 0 },
        },
      } : { version: 1, nodes },
      items: nodes.filter((row) => row.mode === "ready").map(({ ordinal, kind, parent }) =>
        ({ ordinal, kind, parent, attempted: false })) };
  }
  if (params.get("fleetFixture") === "acp-recovery" && params.get("backgroundResume") === "1"
    && params.get("backgroundHistoryResume") === "1" && request?.generation === generation
    && request.taskId === "T-142" && request.dispatchId === "disp-142" && request.answer === undefined
    && request.foreground === undefined) {
    const available = [
      { kind: "terminal", ordinal: 1, parent: 0, attempted: false },
      { kind: "toolCall", ordinal: 2, parent: 0, attempted: false },
      { kind: "subagent", ordinal: 3, parent: 0, attempted: false },
    ];
    const mode = params.get("directOptions");
    const all = mode === "none";
    const partial = all || mode === "remaining" || mode === "mismatch";
    return { generation, taskId: request.taskId, dispatchId: request.dispatchId, status: "available",
      review: crypto.randomUUID(), expiresAtMs: Date.now() + 60_000,
      items: all ? [] : partial ? available.slice(1) : available,
      ...(partial && { unavailable: {
        reported: true, terminals: mode === "mismatch" ? 0 : 1, toolCalls: all || mode === "mismatch" ? 1 : 0,
        subagents: all ? 1 : 0, other: 0,
      } }),
    };
  }
  if (new URLSearchParams(window.location.search).get("fleetFixture") === "acp-interrupt"
    && request?.generation === generation && request.foreground === true && request.answer === undefined
    && request.taskId === "T-141" && request.dispatchId === "disp-141") {
    return { generation, taskId: request.taskId, dispatchId: request.dispatchId, status: "running",
      review: "80000000-0000-4000-8000-000000000001", expiresAtMs: Date.now() + 60_000 };
  }
  return acpFixture(args, generation);
}

export function acpFixture(args: Record<string, unknown>, generation: string) {
  const request = args.request as Record<string, unknown> | undefined;
  if (new URLSearchParams(window.location.search).get("fleetFixture") !== "acp-background"
    || request?.generation !== generation || request.answer !== undefined
    || request.taskId !== "T-141" || request.dispatchId !== "disp-141") {
    throw new Error("A live ACP v2 session is required");
  }
  return {
    generation, taskId: request.taskId, dispatchId: request.dispatchId, status: "available",
    review: "70000000-0000-4000-8000-000000000001", expiresAtMs: Date.now() + 60_000,
    items: [
      { kind: "terminal", ordinal: 1, parent: 0, attempted: false },
      { kind: "subagent", ordinal: 2, parent: 0, attempted: false },
      { kind: "toolCall", ordinal: 3, parent: 2, attempted: false },
      { kind: "terminal", ordinal: 4, parent: 0, attempted: true },
    ],
  };
}


export function streamFixture(args: Record<string, unknown>, generation: string, state: {
  streamRead?: number; geminiExpires?: number; deepSeekExpires?: number;
}) {
  const request = args.request as Record<string, unknown> | undefined;
  const mode = new URLSearchParams(window.location.search).get("fleetFixture");
  if (mode === "deepseek-review" || mode === "deepseek-result") {
    state.deepSeekExpires ??= Date.now() + 300_000;
    const transport = new URLSearchParams(window.location.search).get("deepSeekTransport");
    return deepSeekView(request, generation, mode === "deepseek-result", state.deepSeekExpires, transport);
  }
  if (mode === "gemini-plan") return geminiPlanPreview(request, generation);
  if (mode === "gemini-review" || mode === "gemini-result") {
    // No account, credentials, approval receipt or network operation in a browser.
    if (request?.generation !== generation || request.dispatchId !== "disp-141" || Object.keys(request).length !== 2) {
      throw new Error("Native owner review required");
    }
    const dialog = new URLSearchParams(location.search).has("geminiDialog");
    const pair = [{ role: "user", parts: [{ text: "Disposable Gemini objective" }] },
      { role: "model", parts: [{ text: "Disposable Gemini answer. <b>Plain text</b>" }] }];
    const ticket = { generation, dispatchId: "disp-141", taskId: "T-141", provider: "google-gemini",
      operationId: "10000000-0000-4000-8000-000000000000", model: "gemini-test-model", accountAlias: "b".repeat(16) };
    if (mode === "gemini-result") {
      state.geminiExpires ??= Date.now() + 300_000;
      return { ...ticket, status: "geminiResult", review: "f".repeat(64), revision: "4",
        ...(dialog ? { dialog: { review: "9".repeat(64), prompt: "Disposable Gemini objective", limitNano: "20000000" } } : {}),
        expiresAtMs: state.geminiExpires, text: "Disposable Gemini answer. <b>Plain text</b>" };
    }
    const streamMode = new URLSearchParams(window.location.search).get("geminiStream");
    const streamEndpoint = "https://generativelanguage.googleapis.com/v1beta/models/gemini-test-model:streamGenerateContent?alt=sse";
    if (streamMode === "reading" || streamMode === "regressed") {
      state.streamRead = (state.streamRead ?? 0) + 1;
      state.geminiExpires ??= Date.now() + 120000;
      return { ...ticket, previewOnly: true, status: "sending", review: "a".repeat(64), endpoint: streamEndpoint,
        expiresAtMs: state.geminiExpires, responseStream: true, availabilityCheck: false,
        verifiedBytes: streamMode === "regressed" && state.streamRead > 1 ? 1 : 4096 };
    }
    return { ...ticket, previewOnly: true, status: "pending", review: "a".repeat(64),
      responseStream: streamMode === "preview", verifiedBytes: 0, availabilityCheck: false,
      ceiling: { requestNanoUsd: "20000000", requests: 1, totalNanoUsd: "20000000" },
      endpoint: streamMode === "preview" ? streamEndpoint : "https://generativelanguage.googleapis.com/v1beta/models/gemini-test-model:generateContent",
      expiresAtMs: Date.now() + 120000, route: { mode: "settings" }, beta: null,
      ...(dialog ? { contextReview: "c".repeat(64) } : {}),
      body: JSON.stringify({ contents: dialog ? [...pair, { role: "user", parts: [{ text: "Explain the public example" }] }] : [pair[0]],
        generationConfig: { candidateCount: 1, responseMimeType: "text/plain", maxOutputTokens: 256 } }) };
  }
  if (mode === "model-stream" && request?.generation === generation
    && request.dispatchId === "disp-141" && request.answer === undefined) {
    state.streamRead = (state.streamRead ?? 0) + 1;
    return { generation, dispatchId: request.dispatchId, taskId: "T-141", provider: "claude-code",
      previewOnly: true, status: "sending", responseStream: true, verifiedBytes: state.streamRead === 2 ? 1 : 32768,
      operationId: "10000000-0000-4000-8000-000000000000", accountAlias: "a".repeat(16), review: "b".repeat(64),
      model: "claude-example", endpoint: "https://api.anthropic.com/v1/messages", expiresAtMs: 4102444800000 };
  }
  return modelFixture(args, generation);
}
