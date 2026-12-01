export const officeWorkspaces = [
  ["taoffice-word", "Word"],
  ["taoffice-excel", "Excel"],
  ["taoffice-ppt", "PowerPoint"],
  ["taoffice-pdf", "PDF"],
  ["taoffice-visio", "Visio"],
  ["taoffice-project", "Project"],
] as const;

export const officeToolWorkspaces = [
  ["taoffice-image", "TaOffice Image"],
  ["taoffice-video", "TaOffice Video"],
] as const;

const workspaces = [["notepad", "Tao Notepad"], ...officeWorkspaces, ...officeToolWorkspaces] as const;

export type DocumentWorkspace = (typeof workspaces)[number][0];

const names: ReadonlyMap<string, string> = new Map(workspaces);

export function isDocumentWorkspace(value: string): value is DocumentWorkspace {
  return names.has(value);
}

export function documentWorkspaceName(workspace: DocumentWorkspace): string {
  return names.get(workspace)!;
}
