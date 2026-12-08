import { useEffect } from "react";
import { pluginFrontendStatus, usePluginFrontendStore } from "../stores/pluginFrontendStore";

export function usePluginFrontendRegistry(slug?: string) {
  const state = usePluginFrontendStore();
  useEffect(() => state.attach(slug), [state.attach, slug]);
  const status = slug ? pluginFrontendStatus(state, slug) : state.status;
  return status === state.status ? state : { ...state, status };
}
