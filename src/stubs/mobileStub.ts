// Browser preview only: no native listener is created by these settings stubs.
import { feishuStub } from "./feishuStub";
import type { MobileListenerConfig } from "../lib/mobileListener";

const listenerKey = "taomni-preview-mobile-listener";
function listenerConfig(): MobileListenerConfig {
  const raw = localStorage.getItem(listenerKey);
  return raw ? JSON.parse(raw) as MobileListenerConfig : { allowed_hosts: [], allow_all_hosts: false };
}
interface StubDevice {
  id: string;
  label: string;
  capabilities: { observe: boolean; reply: boolean; approve: boolean; operate: boolean };
  person_verified_at: number | null;
}
interface Status { enabled: boolean; address: string | null; failed_attempts: number; devices: StubDevice[]; allow_open_sessions: boolean; allow_screen_capture: boolean }
let status: Status = { enabled: false, address: null, failed_attempts: 0, devices: [], allow_open_sessions: false, allow_screen_capture: false };
const pendingChallenges = new Map<string, string>();
export async function mobileStub(command: string, args?: Record<string, unknown>) {
  if (command.startsWith("mobile_feishu_")) return feishuStub(command, args);
  if (command === "mobile_status" && new URLSearchParams(window.location.search).get("fleetFixture") === "run-tools") {
    // Isolated browser QA fixture for selector and error-state coverage only.
    // No device is registered and no native listener or transfer is created.
    return { ...structuredClone(status), devices: [
      { id: "preview-observer", label: "QA observer", person_verified_at: null,
        capabilities: { observe: true, reply: false, approve: false, operate: false } },
      { id: "preview-trusted-phone", label: "QA paired phone", person_verified_at: null,
        capabilities: { observe: true, reply: false, approve: false, operate: true } },
    ] };
  }
  if (command === "mobile_device_set_capabilities") {
    const dev = status.devices.find((d) => d.id === args?.deviceId);
    const caps = args?.capabilities as StubDevice["capabilities"];
    if (dev && caps) dev.capabilities = { ...caps };
    return caps;
  }
  if (command === "mobile_device_begin_person_verify") {
    const deviceId = String(args?.deviceId ?? "");
    const code = "TAOMNI-904218";
    pendingChallenges.set(deviceId, code);
    return { device_id: deviceId, challenge_code: code, expires_in_secs: 60 };
  }
  if (command === "mobile_device_verify_person") {
    const deviceId = String(args?.deviceId ?? "");
    const code = String(args?.challengeCode ?? "");
    if (!code || pendingChallenges.get(deviceId) !== code) throw new Error("person_verify_challenge_invalid");
    pendingChallenges.delete(deviceId);
    const dev = status.devices.find((d) => d.id === deviceId);
    if (dev) dev.person_verified_at = Math.floor(Date.now() / 1000);
    return true;
  }
  if (command === "mobile_listener_get") return listenerConfig();
  if (command === "mobile_listener_save") {
    const config = args?.config as MobileListenerConfig;
    if (!config || !Array.isArray(config.allowed_hosts) || typeof config.allow_all_hosts !== "boolean") throw new Error("invalid_mobile_listener_config");
    if (config.allowed_hosts.length > 32) throw new Error("too_many_mobile_hosts");
    const hosts = config.allowed_hosts.map(host => host.trim().toLowerCase());
    if (hosts.some(host => {
      if (!host || host.length > 255 || /[\s/@?#*\\]/.test(host) || host.endsWith(":")) return true;
      try {
        const url = new URL(`http://${host}`);
        return !url.hostname || url.pathname !== "/";
      } catch { return true; }
    })) throw new Error("invalid_mobile_host");
    const next = { allowed_hosts: [...new Set(hosts)], allow_all_hosts: config.allow_all_hosts };
    localStorage.setItem(listenerKey, JSON.stringify(next));
    return next;
  }
  if (command === "mobile_start") status = { ...status, enabled: true, address: `http://127.0.0.1:${args?.port || 8787}` };
  if (command === "mobile_stop") status = { ...status, enabled: false, address: null };
  if (command === "mobile_pairing_code") return "preview-only-pairing-code";
  if (command === "mobile_revoke") return;
  if (command === "mobile_set_open_sessions") { status = { ...status, allow_open_sessions: !!args?.enabled }; return status.allow_open_sessions; }
  if (command === "mobile_set_screen_capture") { status = { ...status, allow_screen_capture: !!args?.enabled }; return status.allow_screen_capture; }
  if (command === "mobile_claim_open_session") return status.enabled && status.allow_open_sessions;
  if (command === "mobile_terminal_title" || command === "mobile_open_session_result") return true;
  return structuredClone(status);
}
