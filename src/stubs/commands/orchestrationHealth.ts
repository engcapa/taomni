// Renderer examples expose a review or a pre-existing short-lived entry.
// A socket, positive decision and readiness result require the native host.
import type { Binding, HealthTarget } from "../../lib/orchestration/healthTunnel";

export function publicHealthTarget(): HealthTarget {
  return { id: "build_preview", engine: "ssh", host: "preview.invalid", port: 2222, targetRef: "a".repeat(64),
    environment: "test", classification: "public", principal: "taomni_preview",
    ssh: { root: "/", hostKeySha256: "SHA256:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE",
      health: { address: "127.0.0.1", port: 48117, ttlSecs: 30, protocol: "http-ready-v1" } } };
}
const review = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
const operationId = "36f73549-09d6-4639-9c90-cc3226fec014";
let open: { url: string; startedAtMs: number } | undefined;

export function healthFixture(binding: Omit<Binding, "subscriber">, command: {
  type: string; action?: { type: string; targetRef?: string; subscriber?: string; route?: unknown }; review?: string;
}) {
  const target = publicHealthTarget();
  const mode = new URLSearchParams(location.search).get("publicHealth");
  if (!open || open.url !== location.href) open = { url: location.href, startedAtMs: Date.now() - 100 };
  const listening = mode === "listening" || mode === "mismatch";
  const startedAtMs = open.startedAtMs - (listening ? 0 : 60_000);
  const expiresAtMs = startedAtMs + 30_000;
  if (command.type === "history") return { ...binding, status: "history", items: [{
    operationId, dispatchId: binding.dispatchId, state: listening ? expiresAtMs > Date.now() ? "reading" : "expired" : "permissions",
    startedAtMs, updatedAtMs: startedAtMs + 50, expiresAtMs,
  }] };
  if (command.type === "dismiss" && command.review === review) return { ...binding, status: "dismissed", review };
  if (!listening && command.type === "list") return { ...binding, status: "catalog", targets: [target], route: { mode: "settings" } };
  const action = command.action;
  if (command.type === "tunnel" && action?.subscriber) {
    if (action.type === "tunnel.list" && listening) return { ...binding, status: "tunnels", subscriber: action.subscriber,
      items: [{ operationId, state: "listening", bindAddr: mode === "mismatch" ? "0.0.0.0" : "127.0.0.1", port: 53249,
        targetRef: target.targetRef, expiresAtMs }] };
    if (action.type === "tunnel.review" && !listening && action.targetRef === target.targetRef) return {
      ...binding, status: "review", review, target, hostChanged: mode === "host", tunnelOwner: action.subscriber,
      route: action.route, expiresAtMs: Date.now() + 60_000,
    };
  }
  throw new Error("A real readiness tunnel requires an isolated SSH service");
}
