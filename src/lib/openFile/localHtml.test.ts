import { describe, expect, it, vi } from "vitest";
import { openLocalHtmlWithProvider, type LocalHtmlOpenProvider, type OpenLocalHtmlRequest } from "./localHtml";

const request: OpenLocalHtmlRequest = {
  documentKey: "/local/sample.htm", path: "/local/sample.htm", source: "local", requestId: "request-1",
};
function mockProvider() {
  return {
    preparePolicy: vi.fn(async () => undefined),
    nextRequestId: vi.fn(() => "generated"),
    grant: vi.fn(async () => ({ grantId: "grant", path: "/canonical/sample.htm" })),
    revoke: vi.fn(async (_id: string) => undefined),
    existingOwner: vi.fn((): string | undefined => undefined),
    open: vi.fn(async () => ({ ownerId: undefined as string | undefined, operationId: "operation", disposition: "queued" as const })),
    waitForOwner: vi.fn(async (): Promise<string | undefined> => "preview"),
    reference: vi.fn((id: string) => "preview:" + id),
    failure: vi.fn(() => ({ kind: "cancelled" as const })),
  } satisfies LocalHtmlOpenProvider;
}
describe("Core local HTML opening provider", () => {
  it("returns a provider-independent stable reference for the canonical entry", async () => {
    const provider = mockProvider();
    expect(await openLocalHtmlWithProvider(provider, request)).toEqual({
      kind: "opened", ownerId: "preview", previewRef: "preview:preview",
      path: "/canonical/sample.htm", source: "local", disposition: "queued",
    });
    expect(provider.grant).toHaveBeenCalledWith({path: "/local/sample.htm", source: "local", requestId: "request-1"});
    expect(provider.open).toHaveBeenCalledWith("grant", "request-1");
  });
  it("does not call any provider operation after cancellation before the grant", async () => {
    const provider = mockProvider(), controller = new AbortController();
    controller.abort();
    expect(await openLocalHtmlWithProvider(provider, {...request, signal: controller.signal})).toEqual({kind: "cancelled"});
    expect(provider.preparePolicy).not.toHaveBeenCalled();
    expect(provider.grant).not.toHaveBeenCalled();
  });
  it("does not consume a grant after the original owner is replaced during policy lookup", async () => {
    const provider = mockProvider();
    let current = true, done!: () => void;
    provider.preparePolicy.mockImplementationOnce(() => new Promise(resolve => { done = () => resolve(undefined); }));
    const pending = openLocalHtmlWithProvider(provider, {...request, stillCurrent: () => current});
    current = false; done();
    expect(await pending).toEqual({kind: "stale"});
    expect(provider.open).not.toHaveBeenCalled();
    expect(provider.revoke).toHaveBeenCalledWith("grant");
  });
  it("does not deliver a reference from a late owner publication", async () => {
    const provider = mockProvider();
    const controller = new AbortController();
    provider.waitForOwner.mockImplementationOnce(async () => {controller.abort(); return "late";});
    expect(await openLocalHtmlWithProvider(provider, {...request, signal: controller.signal})).toEqual({kind: "cancelled"});
    expect(provider.reference).not.toHaveBeenCalled();
    expect(provider.revoke).not.toHaveBeenCalled();
  });
  it("preserves distinct operation references when no local owner is observable", async () => {
    const provider = mockProvider();
    provider.waitForOwner.mockResolvedValueOnce(undefined);
    expect(await openLocalHtmlWithProvider(provider, request)).toMatchObject({
      kind: "opened", previewRef: "preview:operation", ownerId: "",
    });
  });
});
