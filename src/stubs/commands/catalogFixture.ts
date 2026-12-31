import { catalogPins, type CatalogEntry } from "../../lib/orchestration/agentCatalog";

// Renderer-only examples for the read-only list. They never authorize a
// launch, a host challenge or a positive isolation claim.
export function catalogFixture(command: string, requestId: string) {
  if (command === "agent.catalog") {
    const agents = Array.from(catalogPins, ([id, [name, transport]]): CatalogEntry => {
      const tier = transport === "pty" ? "tier3" : transport === "acp_v2" ? "tier2" : "tier1";
      return {
        id, name, transport, tier,
        support: tier === "tier1" ? "supported" : "unverified",
        executionBoundary: transport === "builtin" ? "local_inspection"
          : tier === "tier1" ? "managed_prerequisites" : "not_dispatchable",
      };
    });
    if (new URLSearchParams(location.search).get("catalogFault") === "duplicate") {
      agents[agents.length - 1] = { ...agents[0] };
    }
    return { ok: true, requestId, result: { agents } };
  }
  if (command === "platform.probe") return { ok: true, requestId, result: { probe: {
    platform: "browser", evidenceVersion: "preview", processTreeControl: "unverified",
    filesystemSandbox: "unverified", networkIsolation: "unverified",
  } } };
}
