import { invoke } from "@tauri-apps/api/core";

type Endpoint = "orchestration_workbook_session" | "orchestration_browser_session" | "orchestration_local_chat" | "orchestration_note_session" | "orchestration_storage_session" | "orchestration_remote_session" | "orchestration_database_session" | "orchestration_workspace_job";
export interface OperationBinding {
  generation: string;
  taskId: string;
  dispatchId: string | null;
}

export const uuid = (raw: unknown) => typeof raw === "string"
  && /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(raw);
export const fields = (value: unknown, size: number) => !!value && typeof value === "object"
  && !Array.isArray(value) && Object.keys(value).length === size;
export const time = (raw: number) => Number.isSafeInteger(raw) && raw > 0 && raw < 8.64e15;

export function operationApi(endpoint: Endpoint) {
  async function request<T>(binding: OperationBinding, command: { type: string; [k: string]: unknown }, size: number) {
    const result = await invoke<T & OperationBinding>(endpoint, { request: { ...binding, command } });
    if (!fields(result, size + 3) || result.generation !== binding.generation || result.taskId !== binding.taskId
      || result.dispatchId !== binding.dispatchId) throw new Error();
    return result;
  }

  async function decide(binding: OperationBinding, review: string, allow: boolean, acknowledgeHostChange = false,
    disclosure?: "notes" | "chat" | "document" | "link") {
    const required = !allow ? undefined : endpoint === "orchestration_note_session" ? "notes"
      : endpoint === "orchestration_local_chat" ? "chat" : endpoint === "orchestration_browser_session"
        ? disclosure === "link" ? "link" : "document" : undefined;
    if (!uuid(review) || required !== disclosure) throw new Error();
    if (acknowledgeHostChange && (!allow || endpoint !== "orchestration_remote_session")) throw new Error();
    if (!allow) {
      const reply = await request<{ status: string; review: string }>(binding, { type: "dismiss", review }, 2);
      if (reply.status !== "dismissed" || reply.review !== review) throw new Error();
      return;
    }
    const reply = await request<{ status: string; review: string; operationId: string; expiresAtMs: number }>(
      binding, { type: "start", review, confirmed: true, ...(acknowledgeHostChange ? { acknowledgeHostChange: true } : {}),
        ...(disclosure === "link" ? { acknowledgePublicLink: true } : {}),
        ...(disclosure === "document" ? { acknowledgePublicDocument: true } : {}),
        ...(disclosure === "chat" ? { acknowledgePublicChat: true } : {}),
        ...(disclosure === "notes" ? { acknowledgePublicNotes: true } : {}) }, 4);
    if (reply.status !== "started" || reply.review !== review || !uuid(reply.operationId)
      || !time(reply.expiresAtMs) || reply.expiresAtMs > Date.now() + 90000 || reply.expiresAtMs <= Date.now()) throw new Error();
    return reply.operationId;
  }

  async function cancel(binding: OperationBinding, operationId: string) {
    if (!uuid(operationId)) throw new Error();
    const reply = await request<{ status: string; operationId: string }>(binding, { type: "cancel", operationId }, 2);
    if (reply.operationId !== operationId || (reply.status !== "cancelling" && reply.status !== "revoked")) throw new Error();
  }

  return { request, decide, cancel };
}
