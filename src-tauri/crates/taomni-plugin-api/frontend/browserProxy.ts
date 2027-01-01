import type { ComponentType } from "react";

export interface IndependentProxyTarget {
  hostInstance: string;
  identityId: string;
  revision: number;
  review: {
    applicationRevision: string;
    policyRevision: number;
    routeRevision: number;
    tabs: number;
    downloads: number;
  };
}

/** Only the immutable owner, endpoint preview and completion cross the
 * signed browser boundary. The shared Settings editor owns draft secrets. */
export interface IndependentProxyProps {
  target: IndependentProxyTarget;
  name: string;
  review: (endpoint: string, signal: AbortSignal) => Promise<boolean>;
  close: (saved: boolean) => void;
}

export type IndependentProxyEditor = ComponentType<IndependentProxyProps>;
