import type { AppProxyConfig } from "../../lib/ipc/proxy";

type Editor = AppProxyConfig & { projectionVersion: 1; area: "application"; editId: string };

export function isApplicationEditor(view?: AppProxyConfig): view is Editor {
  return view?.projectionVersion === 1 && view.area === "application" &&
    typeof view.editId === "string" && view.editId.trim().length > 0;
}

/** Only Core can issue and rotate the application editor. The embedded
 * feature panels use their own save callbacks and never enter this path. */
export async function saveApplicationEdit(
  current: AppProxyConfig,
  candidate: AppProxyConfig,
  save: (value: AppProxyConfig) => Promise<AppProxyConfig | undefined>,
): Promise<AppProxyConfig> {
  if (!isApplicationEditor(current) || !isApplicationEditor(candidate) || current.editId !== candidate.editId) {
    throw new Error("proxy-editor-owner");
  }
  const receipt = await save(candidate);
  if (!isApplicationEditor(receipt)) throw new Error("proxy-editor-stale");
  return receipt;
}
