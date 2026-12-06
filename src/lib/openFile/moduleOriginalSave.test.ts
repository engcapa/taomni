import { describe, expect, it } from "vitest";
import { usesEditLease, usesOriginalSave } from "./moduleOriginalSave";

describe("PDF document leases", () => {
  it("enables PdfCraft original saves after the copy-only versions", () => {
    expect(usesOriginalSave("taoffice-pdf", "0.3.19", "pdf")).toBe(true);
    expect(usesOriginalSave("taoffice-pdf", "0.3.34", "pdf")).toBe(false);
    expect(usesEditLease("taoffice-pdf", "0.3.34", "pdf")).toBe(true);
    expect(usesOriginalSave("taoffice-pdf", "0.3.35", "pdf")).toBe(true);
    expect(usesOriginalSave("taoffice-pdf", "0.3.35-rc.1", "pdf")).toBe(false);
  });
});

describe("Project document leases", () => {
  it("enables original saves for MPPX with Project 0.6.6", () => {
    expect(usesOriginalSave("taoffice-project", "0.6.6", "mppx")).toBe(true);
    expect(usesOriginalSave("taoffice-project", "0.6.6-rc.1", "mppx")).toBe(false);
    expect(usesOriginalSave("taoffice-project", "0.6.6", "xml")).toBe(false);
    expect(usesOriginalSave("taoffice-project", "0.6.6", "mpx")).toBe(false);
  });

  it("keeps the existing MPPX draft lease for Project 0.6.5", () => {
    expect(usesEditLease("taoffice-project", "0.6.5", "mppx")).toBe(true);
    expect(usesOriginalSave("taoffice-project", "0.6.5", "mppx")).toBe(false);
    expect(usesEditLease("taoffice-project", "0.6.4", "mppx")).toBe(false);
  });
});
