import { create } from "zustand";
import type { WorkspaceFileMenu } from "../components/editor/workspace/workspaceHostIntegration";

/** DOM destinations only; buffers and project lifetimes remain in CodeWorkspace. */
export const useWorkspaceEditorHostStore = create<{
  hosts: Record<string, HTMLElement>;
  setHost: (workspaceId: string, element: HTMLElement | null) => void;
  tabHosts: Record<string, HTMLElement>;
  setTabHost: (workspaceId: string, element: HTMLElement | null) => void;
  terminalHosts: Record<string, HTMLElement>;
  setTerminalHost: (workspaceId: string, element: HTMLElement | null) => void;
  fileMenus: Record<string, Record<string, WorkspaceFileMenu>>;
  setFileMenu: (workspaceId: string, groupId: string, menu: WorkspaceFileMenu | null) => void;
}>((set) => ({
  hosts: {},
  tabHosts: {},
  setTabHost: (workspaceId, element) => set((state) => {
    if ((state.tabHosts[workspaceId] ?? null) === element) return state;
    const tabHosts = { ...state.tabHosts };
    if (element) tabHosts[workspaceId] = element;
    else delete tabHosts[workspaceId];
    return { tabHosts };
  }),
  terminalHosts: {},
  setTerminalHost: (workspaceId, element) => set((state) => {
    if (state.terminalHosts[workspaceId] === element || !element && !state.terminalHosts[workspaceId]) return state;
    const terminalHosts = { ...state.terminalHosts };
    if (element) terminalHosts[workspaceId] = element;
    else delete terminalHosts[workspaceId];
    return { terminalHosts };
  }),
  fileMenus: {},
  setFileMenu: (workspaceId, groupId, menu) => set((state) => {
    const current = state.fileMenus[workspaceId] ?? {};
    if (current[groupId] === menu || !menu && !current[groupId]) return state;
    const next = { ...current };
    if (menu) next[groupId] = menu;
    else delete next[groupId];
    return { fileMenus: { ...state.fileMenus, [workspaceId]: next } };
  }),
  setHost: (workspaceId, element) => set((state) => {
    if (state.hosts[workspaceId] === element || !element && !state.hosts[workspaceId]) return state;
    const hosts = { ...state.hosts };
    if (element) hosts[workspaceId] = element;
    else delete hosts[workspaceId];
    return { hosts };
  }),
}));
