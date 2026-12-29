const bytes = (text: string) => new TextEncoder().encode(text).length;

export function safeModelText(text: unknown, limit: number): text is string {
  return typeof text === "string" && text.trim().length > 0 && bytes(text) <= limit
    && !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f-\u009f\u061c\u200b-\u200f\u202a-\u202e\u2060-\u206f\ufeff]/.test(text)
    && !/-----begin |sk-ant-|sk-proj-|ghp_|github_pat_|xoxb-|bearer eyj|lease-[a-f0-9]{32}/i.test(text)
    && !text.includes("AIza");
}
