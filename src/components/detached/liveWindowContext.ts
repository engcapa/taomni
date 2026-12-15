import { createContext, useContext } from "react";

export type BeforeWindowMove = () => Promise<void> | void;

export const LiveWindowContext = createContext<{
  child: HTMLElement | null;
  guards: Set<BeforeWindowMove>;
} | null>(null);

export function useLiveWindow() {
  return useContext(LiveWindowContext);
}
