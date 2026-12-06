// PdfCraft writes copies. Earlier PDF modules retain their original-file save contract.
export function usesEditLease(slug: string, version: string, extension: string): boolean {
  return usesOriginalSave(slug, version, extension)
    || (slug === "taoffice-pdf" && extension === "pdf" && compareRelease(version, "0.3.31") >= 0)
    || (slug === "taoffice-project" && extension === "mppx" && compareRelease(version, "0.6.5") >= 0);
}

export function usesOriginalSave(slug: string, version: string, extension: string): boolean {
  if (slug === "taoffice-project") {
    return extension === "mppx" && compareRelease(version, "0.6.6") >= 0;
  }
  if (!["docx", "xlsx", "pptx", "pdf", "drawio"].includes(extension)) return false;
  if (slug !== "taoffice-pdf") return true;
  return compareRelease(version, "0.3.20") < 0;
}

function compareRelease(version: string, target: string): number {
  const [release, prerelease] = version.split("+")[0].split("-");
  const comparison = release.localeCompare(target, "en", { numeric: true });
  return comparison || (prerelease ? -1 : 0);
}
