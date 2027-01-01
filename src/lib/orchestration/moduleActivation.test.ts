import word from "../../../src-tauri/plugins/taoffice-word/module.json";
import ppt from "../../../src-tauri/plugins/taoffice-ppt/module.json";
import visio from "../../../src-tauri/plugins/taoffice-visio/module.json";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  cancelModuleReview, enableModule, inspectModule, moduleActivationCommand, nextActivation, reviewModule, sameModule,
  type ActivationBinding, type ModuleEvidence, type ModuleReview,
} from "./moduleActivation";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const now = 1830000000000;
const binding: ActivationBinding = {
  generation: "profile-123", subscriptionId: "sub-abf2ef93ccf94f79906f000000000001",
  operation: "abf2ef93-ccf9-4f79-906f-000000000002", module: "taoffice-image",
};
const item: ModuleEvidence = {
  moduleId: "taomni-plugin-taoffice-image", version: "0.2.5", permission: "fs.readUserFile", archiveSha256: "a".repeat(64),
};
const pdf: ModuleEvidence = {
  ...item, moduleId: "taomni-plugin-taoffice-pdf", version: "0.3.47", archiveSha256: "b".repeat(64),
};
const review: ModuleReview = {
  status: "review", package: item, expiresAtMs: now + 60_000, confirmation: "abf2ef93-ccf9-4f79-906f-000000000003",
};
const disabled = { status: "disabled", package: item };
const reply = (result: unknown, op: ActivationBinding = binding) => invoke.mockResolvedValueOnce({ binding: op, result });

beforeEach(() => {
  vi.spyOn(Date, "now").mockReturnValue(now);
  invoke.mockReset();
});
afterEach(() => { vi.restoreAllMocks(); });

it("uses only the dedicated command with the original owner and complete signed identity", async () => {
  reply(disabled);
  expect(await inspectModule(binding)).toEqual(disabled);
  reply(review);
  const result = await reviewModule(binding);
  expect(result).toEqual(review);
  if (result.status !== "review") throw new Error();
  reply({ status: "activated", package: item });
  expect(await enableModule(binding, result, true)).toEqual({ status: "activated", package: item });
  expect(invoke.mock.calls).toEqual([
    ["plugin_owner_activation", { request: { binding, command: { type: "inspect" } } }],
    ["plugin_owner_activation", { request: { binding, command: { type: "review" } } }],
    ["plugin_owner_activation", { request: { binding, command: {
      type: "enable", approval: { ...item, confirmation: review.confirmation, confirmed: true },
    } } }],
  ]);
});

it("matches a real compact subscription format and the original PDF module ID", async () => {
  const op = nextActivation("platform-dev:namespace:CP1", binding.subscriptionId, "taoffice-pdf");
  reply({ status: "disabled", package: pdf }, op);
  await expect(inspectModule(op)).resolves.toEqual({ status: "disabled", package: pdf });
  reply({ status: "enabled", package: pdf }, op);
  await expect(reviewModule(op)).resolves.toEqual({ status: "enabled", package: pdf });
  reply({ status: "unavailable" }, op);
  await expect(inspectModule(op)).resolves.toEqual({ status: "unavailable" });
});

it("rejects control characters, Unicode separators, invisible format marks and lone surrogates", async () => {
  for (const marker of [" ", "\n", "\t", "\u0000", "\u007f", "\u00a0", "\u200b", "\u202e", "\u2066", "\ud800"]) {
    await expect(inspectModule({ ...binding, generation: "profile" + marker + "scope" })).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("rejects arbitrary modules, alternate request shapes, and noncanonical IDs before invoke", async () => {
  for (const delta of [
    { module: "mail" }, { module: "__proto__" }, { module: "../taoffice-pdf" }, { module: "TaOffice-Image" },
    { generation: "" }, { generation: "a".repeat(257) }, { subscriptionId: "sub-browser-1" },
    { subscriptionId: binding.subscriptionId.toUpperCase() }, { operation: binding.operation.toUpperCase() },
    { operation: binding.operation.replace("4f79", "1f79") }, { operation: "wrong" },
    { path: "/tmp/arbitrary" }, { approval: true }, { host: "unverified" },
  ]) {
    await expect(reviewModule({ ...binding, ...delta } as ActivationBinding)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("refuses unexpected reply or binding fields and changes of profile, operation, target or subscription", async () => {
  for (const b of [
    { ...binding, operation: review.confirmation }, { ...binding, module: "taoffice-pdf" },
    { ...binding, subscriptionId: binding.subscriptionId.replace("0001", "0004") },
    { ...binding, generation: "other" }, { ...binding, hidden: "/tmp/private" }, null,
  ]) {
    invoke.mockResolvedValueOnce({ binding: b, result: disabled });
    await expect(inspectModule(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ binding, result: disabled, host: "untrusted" });
  await expect(inspectModule(binding)).rejects.toThrow();
});

it("rejects foreign archive formats, optional host data, changed permissions and other versions", async () => {
  for (const delta of [
    { moduleId: pdf.moduleId }, { version: "0.2.4" }, { permission: "network.egress" },
    { archiveSha256: "A".repeat(64) }, { archiveSha256: "a".repeat(65) }, { archiveSha256: "0".repeat(63) },
    { archiveSha256: "g".repeat(64) }, { archiveSha256: "a".repeat(64) + "\n" }, { source: "/private" },
  ]) {
    reply({ ...disabled, package: { ...item, ...delta } });
    await expect(inspectModule(binding)).rejects.toThrow();
    reply({ ...review, package: { ...item, ...delta } });
    await expect(reviewModule(binding)).rejects.toThrow();
  }
});

it("rejects late, overlong, non-integral or substituted review credentials", async () => {
  for (const delta of [
    { expiresAtMs: now }, { expiresAtMs: now - 1 }, { expiresAtMs: now + 60_001 }, { expiresAtMs: now + 1.5 },
    { confirmation: "wrong" }, { confirmation: review.confirmation.toUpperCase() }, { extra: "unknown" },
  ]) {
    reply({ ...review, ...delta });
    await expect(reviewModule(binding)).rejects.toThrow();
  }
});

it("cannot send an unchecked review, expired consent or an approval from the other renderer", async () => {
  await expect(enableModule(binding, review, false)).rejects.toThrow();
  await expect(enableModule(binding, { ...review, expiresAtMs: now }, true)).rejects.toThrow();
  await expect(enableModule(binding, { ...review, package: pdf }, true)).rejects.toThrow();
  await expect(enableModule({ ...binding, module: "taoffice-pdf" }, review, true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("an enabled status or a different signed package cannot confirm this activation", async () => {
  for (const result of [
    { status: "enabled", package: item }, { status: "disabled", package: item }, { status: "unavailable" },
    { status: "activated", package: { ...item, archiveSha256: pdf.archiveSha256 } },
    { status: "activated", package: item, confirmation: review.confirmation }, { status: "activated" },
  ]) {
    reply(result);
    await expect(enableModule(binding, review, true)).rejects.toThrow();
  }
  expect(sameModule(item, pdf)).toBe(false);
  expect(sameModule(item, { ...item, archiveSha256: pdf.archiveSha256 })).toBe(false);
});

it("never interprets a status read as a credential or a delayed read as cancellation", async () => {
  reply(review);
  await expect(inspectModule(binding)).rejects.toThrow();
  reply({ status: "cancelled", confirmation: review.confirmation });
  await expect(cancelModuleReview(binding)).rejects.toThrow();
  reply({ status: "cancelled" });
  await cancelModuleReview(binding);
  expect(invoke).toHaveBeenLastCalledWith(moduleActivationCommand, { request: { binding, command: { type: "cancel" } } });
});

it("recognizes only the reviewed TaOffice Visio version, permission and original archive", async () => {
  const op = nextActivation(binding.generation, binding.subscriptionId, "taoffice-visio");
  const diagram = {
    ...item, moduleId: visio.id, version: visio.version, archiveSha256: "c".repeat(64),
  };
  expect(visio.permissions).toEqual([diagram.permission]);
  reply({ status: "disabled", package: diagram }, op);
  await expect(inspectModule(op)).resolves.toEqual({ status: "disabled", package: diagram });
  const grant = { ...review, package: diagram };
  reply(grant, op);
  await expect(reviewModule(op)).resolves.toEqual(grant);
  for (const changed of [item, pdf, { ...diagram, version: "0.4.9" }, { ...diagram, permission: "fs.writeUserFile" }]) {
    reply({ status: "disabled", package: changed }, op);
    await expect(inspectModule(op)).rejects.toThrow();
  }
  const reads = invoke.mock.calls.length;
  await expect(enableModule(binding, grant, true)).rejects.toThrow();
  await expect(enableModule(op, review, true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(reads);
  reply({ status: "activated", package: { ...diagram, archiveSha256: "e".repeat(64) } }, op);
  await expect(enableModule(op, grant, true)).rejects.toThrow();
});

it.each([
  ["taoffice-word", word, ppt, "0.6.54"],
  ["taoffice-ppt", ppt, word, "0.3.64"],
] as const)("pins %s to the reviewed manifest and refuses a different editor", async (slug, m, other, previous) => {
  const op = nextActivation(binding.generation, binding.subscriptionId, slug);
  const original = { ...item, moduleId: m.id, version: m.version };
  expect(m.permissions).toEqual([item.permission]);
  expect(m.commands).toEqual([]);
  expect(m.vaultFixedKeys).toEqual([]);
  reply({ status: "disabled", package: original }, op);
  await expect(inspectModule(op)).resolves.toEqual({ status: "disabled", package: original });
  for (const change of [
    { moduleId: other.id, version: other.version }, { version: previous }, { permission: "fs.writeUserFile" },
  ]) {
    reply({ status: "disabled", package: { ...original, ...change } }, op);
    await expect(inspectModule(op)).rejects.toThrow();
  }
  const before = invoke.mock.calls.length;
  await expect(enableModule(op, { ...review, package: { ...original, moduleId: other.id } }, true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(before);
});
