// PdfCraft currently writes copies. Earlier PDF modules still use the original-file lease.
export function usesOriginalSave(slug: string, version: string, extension: string): boolean {
  if (!["docx", "xlsx", "pptx", "pdf", "drawio"].includes(extension)) return false;
  if (slug !== "taoffice-pdf") return true;
  const [release, prerelease] = version.split("+")[0].split("-");
  const comparison = release.localeCompare("0.3.20", "en", { numeric: true });
  return comparison < 0 || (comparison === 0 && !!prerelease);
}
