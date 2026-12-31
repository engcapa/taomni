/**
 * Browser preview stub handlers for P3 operational commands (`ssh.env_*`, `im.policy_*`, `mcp.*`).
 * Kept separate from `orchestration.ts` to keep stub modules concise and maintainable (R4-11, R4-12).
 */
import type {
  OrchestrationResponse,
  P3ExternalMcpGrant,
  P3FeatureSwitches,
  P3ImPolicy,
  P3SshEnvironment,
} from "../../lib/orchestration/ipc";
import { calculatorExample, resetCalculatorExample } from "./orchestrationCalculatorRates";

interface P3StubState {
  sshEnvs: P3SshEnvironment[];
  imPolicies: P3ImPolicy[];
  mcpGrants: P3ExternalMcpGrant[];
  mcpPort: number;
}

function createInitialP3State(): P3StubState {
  return {
    sshEnvs: [],
    imPolicies: [],
    mcpGrants: [],
    mcpPort: 49210,
  };
}

let p3State = createInitialP3State();

export function resetP3StubState(): void {
  resetCalculatorExample();
  p3State = createInitialP3State();
}

export function handleP3StubCommand(
  command: string,
  params: Record<string, unknown>,
  requestId: string,
  seq: number,
  switches: P3FeatureSwitches,
): OrchestrationResponse | null {
  const now = Date.now();

  if (command === "domain.execute" && params.action === "plugin.invoke" && params.pluginSlug === "calculator") {
    return calculatorExample(params, requestId, seq);
  }

  if (command === "ssh.env_list") {
    return {
      ok: true,
      requestId,
      seq: String(seq),
      result: { environments: p3State.sshEnvs.map((e) => ({ ...e })) },
    };
  }

  if (command === "ssh.env_register") {
    const envId = String(params.envId ?? "").trim();
    const host = String(params.host ?? "").trim();
    const port = Number(params.port ?? 22);
    const restrictedAccount = String(params.restrictedAccount ?? "").trim();
    const hostFingerprint = String(params.hostFingerprint ?? "").trim();
    const worktreeRoot = String(params.worktreeRoot ?? "").trim();
    const credentialVaultRef = String(params.credentialVaultRef ?? "").trim();
    const remoteExecutorPath = String(params.remoteExecutorPath ?? "").trim() || "taomni-remote-exec";
    const remoteExecutorContract = String(params.remoteExecutorContract ?? "").trim() || "taomni-remote-exec.v1";
    if (!envId || !host || !restrictedAccount || !hostFingerprint || !worktreeRoot) {
      return {
        ok: false,
        requestId,
        error: { code: "INVALID_INPUT", retryable: false, messageKey: "orch.error.invalidSshEnvironment" },
      };
    }
    if (credentialVaultRef && (!credentialVaultRef.startsWith("vault:") || credentialVaultRef.includes("PRIVATE KEY"))) {
      return {
        ok: false,
        requestId,
        error: { code: "INVALID_INPUT", retryable: false, messageKey: "orch.error.sshCredentialMustUseVaultRef" },
      };
    }
    const entry: P3SshEnvironment = {
      envId,
      host,
      port,
      restrictedAccount,
      hostFingerprint,
      worktreeRoot,
      credentialVaultRef: credentialVaultRef || null,
      remoteExecutorPath,
      remoteExecutorContract,
      frozen: false,
      freezeReason: null,
    };
    p3State.sshEnvs = [entry, ...p3State.sshEnvs.filter((e) => e.envId !== envId)];
    return {
      ok: true,
      requestId,
      seq: String(seq),
      result: { ...entry },
    };
  }

  if (command === "im.policy_list") {
    return {
      ok: true,
      requestId,
      seq: String(seq),
      result: { policies: p3State.imPolicies.map((p) => ({ ...p })) },
    };
  }

  if (command === "im.policy_set") {
    const id = String(params.id ?? "").trim();
    const platform = String(params.platform ?? "").trim().toLowerCase();
    if (!id || !platform) {
      return {
        ok: false,
        requestId,
        error: { code: "INVALID_INPUT", retryable: false, messageKey: "orch.error.invalidImPolicy" },
      };
    }
    const toStrArr = (v: unknown) => (Array.isArray(v) ? v.map(String).filter(Boolean) : []);
    const rawRepos =
      params.templateRepos && typeof params.templateRepos === "object"
        ? Object.fromEntries(
            Object.entries(params.templateRepos as Record<string, unknown>)
              .map(([k, v]) => [k.trim(), String(v).trim()])
              .filter(([k, v]) => k && v),
          )
        : {};
    const entry: P3ImPolicy = {
      id,
      platform,
      allowedChannels: toStrArr(params.allowedChannels),
      allowedSenders: toStrArr(params.allowedSenders),
      approvalSenders: toStrArr(params.approvalSenders),
      allowedTemplates: toStrArr(params.allowedTemplates),
      templateRepos: rawRepos,
      forwardBodyAndAttachments: Boolean(params.forwardBodyAndAttachments),
      enabled: params.enabled !== false,
    };
    p3State.imPolicies = [entry, ...p3State.imPolicies.filter((p) => p.id !== id)];
    return {
      ok: true,
      requestId,
      seq: String(seq),
      result: { ...entry },
    };
  }

  if (command === "mcp.server_status") {
    return {
      ok: true,
      requestId,
      seq: String(seq),
      result: {
        enabled: switches.externalMcpEnabled,
        running: switches.externalMcpEnabled,
        address: switches.externalMcpEnabled ? `127.0.0.1:${p3State.mcpPort}` : null,
      },
    };
  }

  if (command === "mcp.grant_list") {
    return {
      ok: true,
      requestId,
      seq: String(seq),
      result: { grants: p3State.mcpGrants.map((g) => ({ ...g })) },
    };
  }

  if (command === "mcp.grant_create") {
    if (!switches.externalMcpEnabled) {
      return {
        ok: false,
        requestId,
        error: { code: "SCOPE_DENIED", retryable: false, messageKey: "orch.error.p3ExternalMcpDisabled" },
      };
    }
    const subject = String(params.subject ?? "").trim();
    const mode = params.mode === "supervised" ? "supervised" : "read_only";
    const scopeRaw = (params.resourceScope ?? {}) as {
      allowedRunIds?: unknown[];
      allowedProjectRoots?: unknown[];
    };
    const allowedRunIds = Array.isArray(scopeRaw.allowedRunIds)
      ? scopeRaw.allowedRunIds.map(String).filter(Boolean)
      : [];
    const allowedProjectRoots = Array.isArray(scopeRaw.allowedProjectRoots)
      ? scopeRaw.allowedProjectRoots.map(String).filter(Boolean)
      : [];
    if (!subject || (allowedRunIds.length === 0 && allowedProjectRoots.length === 0)) {
      return {
        ok: false,
        requestId,
        error: { code: "INVALID_INPUT", retryable: false, messageKey: "orch.error.invalidMcpScope" },
      };
    }
    const ttlMs = Math.min(7 * 86_400_000, Math.max(60_000, Number(params.ttlMs ?? 86_400_000)));
    const grantId = `mcp-grant-${seq}`;
    const grant: P3ExternalMcpGrant = {
      grantId,
      subject,
      mode,
      resourceScope: { allowedRunIds, allowedProjectRoots },
      expiresAtMs: now + ttlMs,
      revokedAtMs: null,
      active: true,
    };
    p3State.mcpGrants = [grant, ...p3State.mcpGrants];
    return {
      ok: true,
      requestId,
      seq: String(seq),
      result: {
        ...grant,
        token: `taomni_mcp_once_${grantId}_preview`,
      },
    };
  }

  if (command === "mcp.grant_revoke") {
    const grantId = String(params.grantId ?? "").trim();
    const found = p3State.mcpGrants.find((g) => g.grantId === grantId);
    if (!found) {
      return {
        ok: false,
        requestId,
        error: { code: "NOT_FOUND", retryable: false, messageKey: "orch.error.mcpGrantNotFound" },
      };
    }
    found.revokedAtMs = now;
    found.active = false;
    return {
      ok: true,
      requestId,
      seq: String(seq),
      result: { grantId, revoked: true },
    };
  }

  return null;
}
