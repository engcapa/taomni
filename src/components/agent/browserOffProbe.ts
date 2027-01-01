/** Only called by the isolated QA approval chord. Both modes use the real
 * Agent execution command (the renderer model in preview). Nothing from
 * storage can select a tool, argument, URL, permission or fallback here. */
import { invoke } from "@tauri-apps/api/core";
import { reportAgentBrowserFailure } from "../../lib/agentBrowserGuard";

async function observations() {
  const [modules, cc, acp] = await Promise.all([
    invoke<unknown[]>("plugin_list", { slugs: ["tao-browser"] }),
    invoke<unknown[]>("cc_pending_permission_prompts"),
    invoke<unknown[]>("acp_pending_permission_prompts"),
  ]);
  if (![modules, cc, acp].every(Array.isArray)) throw new Error("missing Agent observations");
  return { modules: modules.length, approvals: cc.length + acp.length };
}

export async function runBrowserOffProbe() {
  const before = await observations();
  try {
    await invoke("agent_execute_tool", {
      tool: "browser_open",
      args: { url: "https://example.test/agent-off" },
    });
  } catch (error) {
    const after = await observations();
    if (!reportAgentBrowserFailure(error)) throw new Error("unexpected Agent response");
    return { outcome: "unavailable", before, after };
  }
  throw new Error("Agent accepted an unavailable action");
}
