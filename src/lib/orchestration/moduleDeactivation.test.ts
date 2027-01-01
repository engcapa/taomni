import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  cancelEditorDisable, disableEditor, reviewEditorDisable,
  cancelPdfDisable, disablePdf, reviewPdfDisable,
  cancelImageDisable, cancelModuleReview, disableImage, enableModule, inspectModule, moduleActivationCommand,
  reviewImageDisable, reviewModule, type ActivationBinding, type DisableReview, type ModuleEvidence, type ModuleReview,
} from "./moduleActivation";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const now = 1_830_000_000_000;
const binding: ActivationBinding = {
  generation: "profile-123", subscriptionId: "sub-abf2ef93ccf94f79906f000000000001",
  operation: "abf2ef93-ccf9-4f79-906f-000000000002", module: "taoffice-image",
};
const item: ModuleEvidence = {
  moduleId: "taomni-plugin-taoffice-image", version: "0.2.5", permission: "fs.readUserFile", archiveSha256: "a".repeat(64),
};
const review: DisableReview = {
  status: "reviewDisable", package: item, expiresAtMs: now + 60_000, confirmation: "abf2ef93-ccf9-4f79-906f-000000000003",
};
const receipt = { status: "deactivated", package: item };
const reply = (result: unknown) => invoke.mockResolvedValueOnce({ binding, result });
const accept = () => disableImage(binding, review, true, true);

beforeEach(() => {
  invoke.mockReset();
  vi.spyOn(Date, "now").mockReturnValue(now);
});

afterEach(() => { vi.restoreAllMocks(); });

it("uses the dedicated command and a one-purpose receipt without a renderer switch or path", async () => {
  reply(review);
  await expect(reviewImageDisable(binding)).resolves.toEqual(review);
  reply(receipt);
  await expect(accept()).resolves.toEqual(receipt);
  expect(invoke.mock.calls).toEqual([
    [moduleActivationCommand, { request: { binding, command: { type: "reviewDisable" } } }],
    [moduleActivationCommand, { request: { binding, command: {
      type: "disable",
      approval: {
        evidence: { ...item, confirmation: review.confirmation, confirmed: true },
        exclusiveSession: true, preserveData: true,
      },
    } } }],
  ]);
});

it("refuses non-Image targets and noncanonical identities on every disable method before invoke", async () => {
  for (const delta of [
    { module: "taoffice-pdf" }, { module: "mail" }, { module: "__proto__" }, { generation: "" },
    { generation: "a\u202eb" }, { subscriptionId: binding.subscriptionId.toUpperCase() },
    { operation: binding.operation.toUpperCase() }, { path: "versions" }, { mode: "exclusive" },
  ]) {
    const candidate = { ...binding, ...delta } as ActivationBinding;
    await expect(reviewImageDisable(candidate)).rejects.toThrow();
    await expect(cancelImageDisable(candidate)).rejects.toThrow();
    await expect(disableImage(candidate, review, true, true)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("blocks changed owner, operation, purpose, package, grant and clock in an image review", async () => {
  for (const delta of [{ generation: "new" }, { subscriptionId: binding.subscriptionId.replace("0001", "0041") },
    { operation: review.confirmation }, { module: "taoffice-pdf" }, { ignored: false }]) {
    invoke.mockResolvedValueOnce({ binding: { ...binding, ...delta }, result: review });
    await expect(reviewImageDisable(binding)).rejects.toThrow();
  }
  for (const delta of [
    { status: "review" }, { status: "enabled" }, { status: "deactivated" }, { confirmation: "untrusted" },
    { expiresAtMs: now }, { expiresAtMs: now + 60_001 }, { expiresAtMs: now + 0.1 },
    { package: { ...item, permission: "network.egress" } }, { permission: "fs.readUserFile" },
    { package: { ...item, archiveSha256: item.archiveSha256.toUpperCase() } },
  ]) {
    reply({ ...review, ...delta });
    await expect(reviewImageDisable(binding)).rejects.toThrow();
  }
});

it("accepts bounded exclusive, used and busy reasons without leaking error detail", async () => {
  for (const status of ["exclusiveRequired", "alreadyUsed", "busy", "unavailable"]) {
    reply({ status });
    await expect(reviewImageDisable(binding)).resolves.toEqual({ status });
    reply({ status, path: "versions" });
    await expect(reviewImageDisable(binding)).rejects.toThrow();
    reply({ status });
    if (status === "unavailable") await expect(reviewModule(binding)).resolves.toEqual({ status });
    else await expect(reviewModule(binding)).rejects.toThrow();
  }
});

it("treats a verified disabled state as observation only and rejects enabled or untyped refusal", async () => {
  reply({ status: "disabled", package: item });
  await expect(reviewImageDisable(binding)).resolves.toEqual({ status: "disabled", package: item });
  for (const result of [
    { status: "enabled", package: item }, { status: "disabled", package: { ...item, version: "0.2.3" } },
    { status: "blocked" }, { status: "busy", retry: true }, { status: "cancelledDisable" },
  ]) {
    reply(result);
    await expect(reviewImageDisable(binding)).rejects.toThrow();
  }
  reply(review);
  await expect(inspectModule(binding)).rejects.toThrow();
});

it("requires both acknowledgements without coercion before invoking the desktop", async () => {
  for (const invalid of [false, null, 1, "true", {}]) {
    await expect(disableImage(binding, review, invalid as boolean, true)).rejects.toThrow();
    await expect(disableImage(binding, review, true, invalid as boolean)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("does not transfer old activation, stale or forged Image proof into a disable request", async () => {
  for (const delta of [
    { status: "review" }, { enabled: false }, { expiresAtMs: now }, { expiresAtMs: now + 60_001 },
    { confirmation: "false" }, { package: { ...item, moduleId: "taomni-plugin-taoffice-pdf" } },
    { package: { ...item, version: "0.2.4" } }, { package: { ...item, archiveSha256: "0".repeat(63) } },
    { package: { ...item, approved: true } }, { package: { ...item, permission: "fs.writeUserFile" } },
  ]) {
    await expect(disableImage(binding, { ...review, ...delta } as DisableReview, true, true)).rejects.toThrow();
  }
  await expect(enableModule(binding, review as unknown as ModuleReview, true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("accepts only matching purpose-specific cancellation and never accepts it as a publication", async () => {
  reply({ status: "cancelledDisable" });
  await expect(cancelImageDisable(binding)).resolves.toBeUndefined();
  expect(invoke).toHaveBeenCalledWith(moduleActivationCommand, { request: { binding, command: { type: "cancelDisable" } } });
  reply({ status: "cancelled" });
  await expect(cancelImageDisable(binding)).rejects.toThrow();
  reply({ status: "cancelledDisable" });
  await expect(cancelModuleReview(binding)).rejects.toThrow();
  reply({ status: "cancelledDisable" });
  await expect(accept()).rejects.toThrow();
});

it("rejects a changed receipt even when the reported operation succeeded", async () => {
  for (const result of [
    { status: "disabled", package: item }, { status: "activated", package: item },
    { ...receipt, package: { ...item, archiveSha256: "b".repeat(64) } },
    { ...receipt, package: { ...item, moduleId: "taomni-plugin-taoffice-pdf" } },
    { ...receipt, package: { ...item, version: "0.2.4" } }, { ...receipt, permission: item.permission },
  ]) {
    reply(result);
    await expect(accept()).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ binding, result: receipt, path: "private" });
  await expect(accept()).rejects.toThrow();
});

it("pins original arguments across deferred IPC instead of accepting a mutated target", async () => {
  const mutableOwner = { ...binding };
  invoke.mockImplementationOnce(async () => {
    mutableOwner.operation = review.confirmation;
    return { binding: mutableOwner, result: receipt };
  });
  await expect(disableImage(mutableOwner, review, true, true)).rejects.toThrow();
  const mutableReview = { ...review, package: { ...item } };
  invoke.mockImplementationOnce(async () => {
    mutableReview.package.archiveSha256 = "b".repeat(64);
    return { binding, result: { ...receipt, package: mutableReview.package } };
  });
  await expect(disableImage(binding, mutableReview, true, true)).rejects.toThrow();
});

it("never retries unknown publication or cancellation through a general lifecycle command", async () => {
  invoke.mockRejectedValue(new Error("transport lost"));
  await expect(accept()).rejects.toThrow();
  await expect(cancelImageDisable(binding)).rejects.toThrow();
  expect(invoke.mock.calls.map(([name, args]) => [name, args.request.command.type])).toEqual([
    [moduleActivationCommand, "disable"], [moduleActivationCommand, "cancelDisable"],
  ]);
});

const documentOwner: ActivationBinding = { ...binding, module: "taoffice-word" };
const editor = { ...item, moduleId: "taomni-plugin-taoffice-word", version: "0.6.55" };
const consent: DisableReview = { ...review, status: "reviewDisableEditor", package: editor };
const editorReply = (result: unknown) => invoke.mockResolvedValueOnce({ binding: documentOwner, result });

it("keeps every Image and editor operation separate and excludes PDF and unknown targets", async () => {
  for (const module of ["taoffice-image", "taoffice-pdf", "taoffice-project", "taoffice-excel", "constructor"]) {
    const owner = { ...binding, module } as ActivationBinding;
    await expect(reviewEditorDisable(owner)).rejects.toThrow();
    await expect(cancelEditorDisable(owner)).rejects.toThrow();
    await expect(disableEditor(owner, consent, true, true)).rejects.toThrow();
  }
  for (const module of ["taoffice-visio", "taoffice-ppt", "taoffice-word"] as const) {
    const owner = { ...binding, module };
    await expect(reviewImageDisable(owner)).rejects.toThrow();
    await expect(cancelImageDisable(owner)).rejects.toThrow();
    await expect(disableImage(owner, consent, true, true)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("rejects editor review replies for a different operation, identity, grant, purpose or deadline", async () => {
  for (const delta of [{ subscriptionId: binding.subscriptionId.replace("0001", "0004") },
    { generation: "next" }, { module: "taoffice-ppt" }, { operation: review.confirmation }]) {
    invoke.mockResolvedValueOnce({ binding: { ...documentOwner, ...delta }, result: consent });
    await expect(reviewEditorDisable(documentOwner)).rejects.toThrow();
  }
  for (const delta of [{ status: "reviewDisable" }, { status: "review" }, { expiresAtMs: now + 60_001 },
    { package: item }, { package: { ...editor, permission: "fs.writeUserFile" } }, { path: "private" },
    { package: { ...editor, version: "0.6.54" } }]) {
    editorReply({ ...consent, ...delta });
    await expect(reviewEditorDisable(documentOwner)).rejects.toThrow();
  }
});

it("refuses stale or partial editor consent before asking Core and never borrows an Image receipt", async () => {
  for (const invalid of [{ ...consent, expiresAtMs: now }, { ...consent, package: item },
    { ...review, package: editor }, { ...consent, package: { ...editor, version: "0.6.54" } }]) {
    await expect(disableEditor(documentOwner, invalid, true, true)).rejects.toThrow();
  }
  await expect(disableEditor(documentOwner, consent, true, false)).rejects.toThrow();
  await expect(disableEditor(documentOwner, consent, false, true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  editorReply({ status: "cancelledDisable" });
  await expect(cancelEditorDisable(documentOwner)).rejects.toThrow();
  for (const result of [{ status: "deactivated", package: editor }, { status: "disabled", package: editor },
    { status: "deactivatedEditor", package: { ...editor, archiveSha256: "b".repeat(64) } }]) {
    editorReply(result);
    await expect(disableEditor(documentOwner, consent, true, true)).rejects.toThrow();
  }
  expect(invoke.mock.calls.map(([, args]) => args.request.command.type)).toEqual([
    "cancelDisableEditor", "disableEditor", "disableEditor", "disableEditor",
  ]);
});

const pdfOwner: ActivationBinding = { ...binding, module: "taoffice-pdf" };
const pdf = { ...item, moduleId: "taomni-plugin-taoffice-pdf", version: "0.3.47" };
const pdfReview: DisableReview = { ...review, status: "reviewDisablePdf", package: pdf };
const pdfReply = (result: unknown) => invoke.mockResolvedValueOnce({ binding: pdfOwner, result });

it("restricts PDF deactivation to the separate purpose at all three boundaries", async () => {
  for (const other of [binding, documentOwner]) {
    await expect(reviewPdfDisable(other)).rejects.toThrow();
    await expect(cancelPdfDisable(other)).rejects.toThrow();
    await expect(disablePdf(other, pdfReview, true, true)).rejects.toThrow();
  }
  await expect(reviewImageDisable(pdfOwner)).rejects.toThrow();
  await expect(reviewEditorDisable(pdfOwner)).rejects.toThrow();
  await expect(disablePdf(pdfOwner, pdfReview, true, false)).rejects.toThrow();
  await expect(disablePdf(pdfOwner, pdfReview, false, true)).rejects.toThrow();
  await expect(disablePdf(pdfOwner, { ...pdfReview, status: "reviewDisableEditor" }, true, true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  for (const bad of [{ ...pdfReview, status: "reviewDisable" }, { ...pdfReview, status: "reviewDisableEditor" },
    { ...pdfReview, package: editor }, { ...pdfReview, package: { ...pdf, version: "0.3.48" } }]) {
    pdfReply(bad);
    await expect(reviewPdfDisable(pdfOwner)).rejects.toThrow();
  }
  pdfReply({ status: "cancelledDisableEditor" });
  await expect(cancelPdfDisable(pdfOwner)).rejects.toThrow();
  for (const bad of [{ status: "deactivatedEditor", package: pdf }, { status: "deactivated", package: pdf },
    { status: "deactivatedPdf", package: { ...pdf, archiveSha256: "f".repeat(64) } }]) {
    pdfReply(bad);
    await expect(disablePdf(pdfOwner, pdfReview, true, true)).rejects.toThrow();
  }
});

it("matches the exact PDF package, decision and deactivation receipt", async () => {
  pdfReply(pdfReview);
  await expect(reviewPdfDisable(pdfOwner)).resolves.toEqual(pdfReview);
  const applied = { status: "deactivatedPdf", package: pdf };
  pdfReply(applied);
  await expect(disablePdf(pdfOwner, pdfReview, true, true)).resolves.toEqual(applied);
  expect(invoke.mock.calls.map(([, args]) => args.request.command.type)).toEqual(["reviewDisablePdf", "disablePdf"]);
});
