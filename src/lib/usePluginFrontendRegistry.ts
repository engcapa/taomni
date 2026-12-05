import { useEffect } from "react";
import { usePluginFrontendStore } from "../stores/pluginFrontendStore";

export function usePluginFrontendRegistry(slug?: string) {
  const state = usePluginFrontendStore();
  useEffect(() => state.attach(slug), [state.attach, slug]);
  return state;
}
