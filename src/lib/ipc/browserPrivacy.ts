import { invoke } from "@tauri-apps/api/core";
export const categories = [
  "history",
  "cookies",
  "cache",
  "download-records",
  "site-permissions",
  "restore",
  "external-apps",
  "project-grants",
] as const;
export type Category = (typeof categories)[number];
export type Range = "hour" | "day" | "week" | "month" | "all";
export interface Pair {
  identityId: string;
  category: Category;
}
export interface Targets {
  revision: number;
  current: string;
  identities: [string, string][];
}
export interface Selection {
  revision: number;
  identities: string[];
  categories: Category[];
  range: Range;
}
export interface Review {
  token: string;
  pairs: Pair[];
  range: Range;
  since: number;
  until: number;
  broader: boolean;
}
export interface Outcome {
  cleared: Pair[];
  failed: { pair: Pair; reason: string }[];
  retry: Review | null;
}
export const privacyTargets = () => invoke<Targets>("browser_privacy_targets");
export const privacyReview = (selection: Selection) =>
  invoke<Review>("browser_privacy_review", { selection });
export const privacyApply = (token: string, acceptBroader: boolean) =>
  invoke<Outcome>("browser_privacy_apply", { token, acceptBroader });
