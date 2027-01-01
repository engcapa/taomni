// Explicit browser examples only. No audio, native picker, speech engine
// or account is accessed by this fixture.
import { reviewedVoiceVersion, voiceWeights, type VoiceChoice, type VoiceCommand, type VoiceOwner } from "../../lib/orchestration/localVoice";

interface Demo {
  item: VoiceChoice;
  phase: "review" | "running" | "ready" | "visible";
  subscription: string;
  checks: number;
  release?: () => void;
}
const records = new WeakMap<object, Demo>();
const slowed = new WeakSet<object>();

export async function voiceFixture(args: Record<string, unknown>, owner: { generation: string }) {
  const query = new URLSearchParams(window.location.search);
  const { generation, subscriptionId, context, command } = args.request as VoiceOwner & { command: VoiceCommand };
  if (query.get("fleetFixture") !== "private-voice" || owner.generation !== generation || !subscriptionId) throw new Error();
  const prior = records.get(owner);
  if (command.type === "clear") {
    if (prior?.item.context === context && prior.subscription === subscriptionId
      && (!command.review || command.review === prior.item.review)) {
      records.delete(owner);
      prior.release?.();
    }
    return { context, cleared: true };
  }
  if (command.type === "inspectModel" && command.confirmed) {
    const model = query.has("smallBase") ? "whisper-base-q8" : "whisper-base";
    const [expectedBytes, expectedSha256] = voiceWeights[model];
    if (query.has("waitModel")) await new Promise((resolve) => window.setTimeout(resolve, 2000));
    if (query.has("modelLost")) throw new Error();
    return { context, model, language: "en", moduleVersion: reviewedVoiceVersion, checkedAtMs: Date.now(),
      expectedBytes, expectedSha256: query.has("wrongModel") ? "e".repeat(64) : expectedSha256,
      status: query.has("modelMissing") ? "access" : query.has("badModel") ? "mismatch" : "verified" };
  }
  if (command.type === "inspectModel") throw new Error();
  if (command.type === "choose") {
    if (query.has("cancelPicker")) return { context, cancelled: true };
    if (query.has("modelMissing")) throw new Error();
    const item: VoiceChoice = {
      context, review: crypto.randomUUID(), expiresAtMs: Date.now() + 120000,
      name: "Brief.wav", digest: "b".repeat(64), samples: 48_000, bytes: 96_044,
      model: "whisper-base", language: "en", moduleVersion: reviewedVoiceVersion,
    };
    records.set(owner, { item, phase: "review", subscription: subscriptionId, checks: 0 });
    return { ...item };
  }
  if (!prior || prior.item.context !== context || prior.subscription !== subscriptionId
    || prior.item.review !== command.review || Date.now() >= prior.item.expiresAtMs) throw new Error();
  const active = { context, review: command.review, expiresAtMs: prior.item.expiresAtMs };
  if (command.type === "check") {
    if (prior.phase === "visible" && query.has("revoke") && prior.checks++ > 1) throw new Error();
    return { ...active, current: true, visible: prior.phase === "visible" };
  }
  if (command.type === "transcribe" && prior.phase === "review" && command.confirmed && command.acknowledgeLocal) {
    prior.phase = "running";
    if (query.has("holdVoice") && !slowed.has(owner)) {
      slowed.add(owner);
      await new Promise<void>((resolve) => {
        const timer = window.setTimeout(resolve, 8000);
        prior.release = () => { window.clearTimeout(timer); resolve(); };
      });
      delete prior.release;
    }
    if (query.has("changed") || prior !== records.get(owner)) throw new Error();
    prior.phase = "ready";
    return { ...active, ready: true };
  }
  if (command.type === "reveal" && prior.phase === "ready") {
    prior.phase = "visible";
    const text = query.has("unsafe") ? "sample@example.invalid" : "A quiet library.\nReturn the book on Friday.";
    return { ...active, current: true, visible: true, text };
  }
  throw new Error();
}
