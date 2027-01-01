// Desktop-only request envelope. Never send a file path, PCM, model,
// transcript, provider, remote URL or arbitrary settings to the command.
import { invoke } from "@tauri-apps/api/core";
import { fields, time, uuid } from "./workerOperation";

// A change requires review of the signed host and both local speech commands.
export const reviewedVoiceVersion = "0.1.1";

export interface VoiceOwner {
  generation: string;
  subscriptionId: string;
  context: string;
}

interface VoiceBinding {
  context: string;
  review: string;
  expiresAtMs: number;
}

export interface VoiceChoice extends VoiceBinding {
  name: string;
  bytes: number;
  digest: string;
  samples: number;
  model: "whisper-base" | "whisper-base-q8";
  language: string;
  moduleVersion: typeof reviewedVoiceVersion;
}

export type VoiceCommand =
  | { type: "choose" }
  | { type: "inspectModel"; confirmed: true }
  | { type: "transcribe"; review: string; confirmed: true; acknowledgeLocal: true }
  | { type: "check" | "reveal"; review: string }
  | { type: "clear"; review?: string };

function request<T>(owner: VoiceOwner, command: VoiceCommand) {
  const { generation, subscriptionId, context } = owner;
  if (!generation || !subscriptionId || !uuid(context)) throw new Error();
  return invoke<T>("orchestration_local_voice", { request: { generation, subscriptionId, context, command } });
}

function live(value: number) {
  const now = Date.now();
  return time(value) && now < value && value <= now + 120_000;
}

const bytes = new TextEncoder();

function valid(owner: VoiceOwner, item: VoiceChoice) {
  if (!fields(item, 10) || item.context !== owner.context || !live(item.expiresAtMs) || !uuid(item.review)) return false;
  if (typeof item.name !== "string" || !/\.wav$/i.test(item.name) || item.name.length < 5 || bytes.encode(item.name).length > 160
    || /^[. ]|[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\\/:*?"<>|]/u.test(item.name)) return false;
  return item.moduleVersion === reviewedVoiceVersion && ["whisper-base", "whisper-base-q8"].includes(item.model)
    && ["auto", "zh", "en", "ja", "ko", "fr", "de", "es", "it"].includes(item.language)
    && Number.isSafeInteger(item.samples) && item.samples >= 4_000 && item.samples <= 480_000
    && item.bytes === 44 + 2 * item.samples && typeof item.digest === "string" && /^[0-9a-f]{64}$/.test(item.digest);
}

// Match the two permitted catalog rows before displaying a result.
export const voiceWeights = {
  "whisper-base": [147951465, "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe"],
  "whisper-base-q8": [81768585, "c577b9a86e7e048a0b7eada054f4dd79a56bbfa911fbdacf900ac5b567cbb7d9"],
} as const;

export interface VoiceModelReport extends Pick<VoiceChoice, "model" | "moduleVersion" | "language" | "context"> {
  checkedAtMs: number;
  expectedBytes: number;
  expectedSha256: string;
  status: "access" | "mismatch" | "verified";
}

export async function inspectVoiceModel(owner: VoiceOwner) {
  const start = Date.now();
  const report = await request<VoiceModelReport>(owner, { type: "inspectModel", confirmed: true });
  if (!fields(report, 8) || report.context !== owner.context || report.moduleVersion !== reviewedVoiceVersion
    || !time(report.checkedAtMs) || report.checkedAtMs < start || report.checkedAtMs > Date.now()
    || Date.now() - report.checkedAtMs >= 30000 || Date.now() - start >= 120000
    || !["access", "mismatch", "verified"].includes(report.status)
    || !["auto", "zh", "en", "ja", "ko", "fr", "de", "es", "it"].includes(report.language)
    || !["whisper-base", "whisper-base-q8"].includes(report.model)) throw new Error();
  const [bytes, sha256] = voiceWeights[report.model];
  if (report.expectedBytes !== bytes || report.expectedSha256 !== sha256) throw new Error();
  return report;
}

export async function chooseWave(owner: VoiceOwner) {
  const result = await request<VoiceChoice & { cancelled?: true }>(owner, { type: "choose" });
  if (fields(result, 2) && result.context === owner.context && result.cancelled === true) return null;
  if (!valid(owner, result)) throw new Error();
  return result as VoiceChoice;
}

export async function clearVoice(owner: VoiceOwner, review?: string) {
  const reply = await request<{ context: string; cleared: true }>(owner, review ? { type: "clear", review } : { type: "clear" });
  if (!fields(reply, 2) || reply.context !== owner.context || reply.cleared !== true) throw new Error();
}

function matches(item: VoiceChoice, reply: VoiceBinding) {
  return item.context === reply.context && item.review === reply.review
    && reply.expiresAtMs === item.expiresAtMs && live(reply.expiresAtMs);
}

interface Current extends VoiceBinding { visible: boolean; current: true }

export async function verifyVoice(owner: VoiceOwner, item: VoiceChoice, visible: boolean) {
  if (!valid(owner, item)) throw new Error();
  const reply = await request<Current>(owner, { type: "check", review: item.review });
  if (!fields(reply, 5) || !matches(item, reply) || reply.current !== true || reply.visible !== visible) throw new Error();
}

function privateText(value: unknown): value is string {
  if (typeof value !== "string" || !value.trim() || value.length > 4096 || bytes.encode(value).length > 4096) return false;
  const lines = value.split("\n");
  return lines.length <= 32 && lines.every((line) => {
    const text = line.normalize("NFKC");
    return bytes.encode(line).length <= 1024 && !/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}@<>]/u.test(text)
      && !/(?:www\.|:\/\/|api[ _-]?key|bearer|token|secret|credential|private[ _-]?key|pass(?:word|code)|密码|口令|验证码|密钥|令牌)/i.test(text)
      && !/[a-z0-9_+=/-]{24}/i.test(text) && text.replace(/[^\p{N}]/gu, "").length < 6;
  });
}

export async function transcribeWave(owner: VoiceOwner, item: VoiceChoice, signal: AbortSignal) {
  if (!valid(owner, item) || signal.aborted) throw new Error();
  const reply = await request<VoiceBinding & { ready: true }>(owner, {
    type: "transcribe", review: item.review, confirmed: true, acknowledgeLocal: true,
  });
  if (signal.aborted || !fields(reply, 4) || !matches(item, reply) || reply.ready !== true) throw new Error();
  const reveal = await request<Current & { text: string }>(owner, { type: "reveal", review: item.review });
  if (signal.aborted || !fields(reveal, 6) || !matches(item, reveal) || reveal.current !== true
    || reveal.visible !== true || !privateText(reveal.text)) throw new Error();
  await verifyVoice(owner, item, true);
  if (signal.aborted) throw new Error();
  return reveal.text;
}
