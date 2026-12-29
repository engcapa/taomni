import { describe, expect, it } from "vitest";
import { rangeOptions, globalRange } from "./backupSettings";
import type { BackupRange, BackupPolicy } from "./backup";

describe("backup category compatibility", () => {
  it.each(["core", "full", "custom"] as const)("expands legacy %s without changing the stored policy", (scope) => {
    const policy: BackupPolicy = { autoBackupEnabled: false, frequency: "weekly", maxRetainedCopies: 7, defaultScope: scope };
    const before = JSON.stringify(policy);
    const options = rangeOptions(globalRange(policy));
    expect(options.includeSessions).toBe(true);
    expect(options.includePlugins).toBe(true);
    expect(options.includeMail).toBe(scope === "full");
    expect(options.includeMailOriginals).toBe(scope === "full");
    expect(options.includeMailAttachments).toBe(scope === "full");
    expect(options.includeServerCertificates).toBe(scope !== "custom");
    expect(JSON.stringify(policy)).toBe(before);
  });
  it.each(["core", "full", "custom"] as const)("does not revive a legacy history selection in %s", scope => {
    const range = { scope, customOptions: { includeConfigs: true, includeBrowserHistory: true } };
    expect(rangeOptions(range)).toMatchObject({ includeConfigs: true });
    expect(rangeOptions(range)).not.toHaveProperty("includeBrowserHistory");
    expect(range.customOptions.includeBrowserHistory).toBe(true);
  });
  it("preserves explicit mail exclusion in full and includes every legacy mail child when enabled", () => {
    for (const scope of ["core", "full"] as const) {
      const options = rangeOptions({ scope, customOptions: { includeMail: false } });
      expect(options.includeMail || options.includeMailOriginals || options.includeMailAttachments).toBe(false);
    }
    const legacy = rangeOptions({ scope: "custom", customOptions: { includeMail: true } });
    expect(legacy.includeMailOriginals && legacy.includeMailAttachments).toBe(true);
    expect(legacy.includeSessions || legacy.includeServerCertificates || legacy.includePlugins).toBe(false);
  });
  it("requires Vault for selected plugin data without changing other custom categories", () => {
    expect(rangeOptions({ scope: "custom", customOptions: { includePlugins: true, includeVault: false } })).toMatchObject({
      includePlugins: true, includeVault: true, includeMfa: false, includeSessions: false,
    });
  });
  it("preserves separate mail children and MFA dependency", () => {
    const range: BackupRange = { scope: "custom", customOptions: { includeMail: true, includeMailOriginals: false, includeMailAttachments: true, includeMfa: true } };
    expect(rangeOptions(range)).toMatchObject({ includeMail: true, includeMailOriginals: false, includeMailAttachments: true, includeMfa: true, includeVault: true });
  });
});
