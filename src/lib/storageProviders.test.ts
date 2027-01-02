import { expect, it } from "vitest";
import { feishu, preferred, providerOf, registry, supports } from "./storageProviders";
import type { StorageStatus } from "./storage";

const account = { id: "a", label: "", account: "Same", registered: true };
const fixture: StorageStatus = {
  proxy: { mode: "app", custom: { enabled: false, mode: "manual", host: "", port: 3128, kind: "http", session_id: "", password_ref: "", username: "" } },
  connections: [{ ...account, id: "b", providerId: "other" }, account],
  datasets: [{ id: "stable", connection: "a", kind: "notes", available: true, automatic: true }],
  spaces: [], active: null,
};

it("preserves unknown ownership and distinguishes absent from empty capabilities", () => {
  const before = JSON.stringify(fixture);
  expect(providerOf(account)).toBe("feishu");
  expect(preferred(fixture)?.id).toBe("a");
  expect(preferred(fixture, "other")?.id).toBe("b");
  expect(registry(fixture)[1]).toMatchObject({ id: "other", available: false });
  expect(registry({ ...fixture, providers: [] }).some((p) => p.available)).toBe(false);
  expect(JSON.stringify(fixture)).toBe(before);
});

it("restricts original files and providers without a device or browse capability", () => {
  expect(supports(feishu, "files", "managed", "original")).toBe(false);
  expect(supports(feishu, "files", "independent", "original")).toBe(true);
  expect(supports({ ...feishu, capabilities: { files: ["managed"] } }, "files", "managed")).toBe(false);
});
