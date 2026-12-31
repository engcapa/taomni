// Fixed public selections are separate projections. An ordinary key,
// counter or hash never inherits set access from a shared Redis engine.
import { fields } from "./workerOperation";

export const identifier = (raw: unknown) => typeof raw === "string" && /^[a-z][a-z0-9_]{0,62}$/.test(raw);

export interface DatabaseEndpoint {
  id: string;
  targetRef: string;
  environment: "test" | "development";
  host: string;
  port: number;
  serverMajor: number;
  principal: string;
}

export interface ScoreMember {
  name: string;
  alias: string;
}

export interface RedisTarget extends DatabaseEndpoint {
  engine: "redis";
  classification?: "public";
  mysql?: never;
  redis: {
    runId: string;
    serverVersion: string;
    projection: "boolean" | "keys" | "counters" | "hashFlags" | "setMembers" | "publicScores";
    publicScores?: { allScoresPublic: boolean; members: ScoreMember[] };
    publicSet?: { allMembersPublic: boolean; members: string[] };
    publicHash?: { allFieldsPublic: boolean; fields: string[] };
    databaseIndex: 0;
    keys: string[];
    rootSha256?: string;
  };
}

export type PublicHashTarget = RedisTarget & {
  classification: "public";
  redis: { projection: "hashFlags"; keys: [string]; publicHash: { allFieldsPublic: true; fields: string[] }; rootSha256: string };
};

function publicWord(s: unknown): s is string {
  return typeof s === "string" && s.length <= 32 && /^[a-z]+(?:_[a-z]+){0,3}$/.test(s)
    && !s.split("_").some((v) => ["id", "key", "otp", "pin", "card", "user", "auth", "mfa", "mail", "pat", "ghp"].includes(v))
    && !/password|secret|token|credential|account|private|address|session|payment|customer|email|phone|login|bearer|github/.test(s);
}

export function isPublicHash(t: RedisTarget): t is PublicHashTarget {
  const r = t.redis;
  const config = r?.publicHash;
  return t.classification === "public" && r?.projection === "hashFlags" && !!config && fields(config, 2)
    && config.allFieldsPublic === true && Array.isArray(config.fields) && config.fields.length > 0 && config.fields.length <= 8
    && config.fields.every(publicWord) && new Set(config.fields).size === config.fields.length
    && !config.fields.includes(t.principal) && !["default", "root", "admin", "administrator", "superuser"].includes(t.principal)
    && Array.isArray(r.keys) && r.keys.length === 1 && typeof r.keys[0] === "string" && r.keys[0].startsWith("public_flags:")
    && publicWord(r.keys[0].slice("public_flags:".length))
    && typeof r.rootSha256 === "string" && /^[a-f0-9]{64}$/.test(r.rootSha256) && !/^0+$/.test(r.rootSha256)
    && !/^0+$/.test(r.runId) && !/^0+$/.test(t.targetRef);
}

export type PublicSetTarget = RedisTarget & {
  classification: "public";
  redis: { projection: "setMembers"; keys: [string]; publicSet: { allMembersPublic: true; members: string[] }; rootSha256: string };
};

function enumLabel(raw: unknown): raw is string {
  return publicWord(raw) && !raw.split("_").some((part) => [
    "admin", "administrator", "role", "roles", "personal", "tenant", "member", "people",
    "customer", "group", "prod", "production", "profile",
  ].includes(part));
}

export function isPublicSet(t: RedisTarget): t is PublicSetTarget {
  const pin = t.redis;
  const spec = pin?.publicSet;
  return t.classification === "public" && pin?.projection === "setMembers" && !("publicHash" in pin)
    && !!spec && fields(spec, 2) && spec.allMembersPublic === true && Array.isArray(spec.members)
    && spec.members.length > 0 && spec.members.length <= 8 && spec.members.every(enumLabel)
    && spec.members.length === new Set(spec.members).size && !spec.members.includes(t.principal)
    && !["default", "root", "admin", "administrator", "superuser"].includes(t.principal)
    && Array.isArray(pin.keys) && pin.keys.length === 1 && typeof pin.keys[0] === "string"
    && pin.keys[0].startsWith("public_set:") && enumLabel(pin.keys[0].slice("public_set:".length))
    && typeof pin.rootSha256 === "string" && /^[a-f0-9]{64}$/.test(pin.rootSha256) && !/^0+$/.test(pin.rootSha256)
    && !/^0+$/.test(pin.runId) && !/^0+$/.test(t.targetRef);
}

export type PublicScoresTarget = RedisTarget & {
  classification: "public";
  redis: { projection: "publicScores"; keys: [string]; publicScores: { allScoresPublic: true; members: ScoreMember[] }; rootSha256: string };
};

function scoreLabel(value: unknown): value is string {
  return enumLabel(value) && !value.split("_").some((part) => [
    "person", "salary", "finance", "balance", "credit", "billing", "pay", "wallet",
    "location", "address", "ip", "device", "access",
  ].includes(part));
}

export function isPublicScores(t: RedisTarget): t is PublicScoresTarget {
  const r = t.redis;
  const spec = r?.publicScores;
  const key = r?.keys?.[0];
  if (t.classification !== "public" || r?.projection !== "publicScores" || "publicSet" in r || "publicHash" in r
    || typeof r.rootSha256 !== "string" || !/^[a-f0-9]{64}$/.test(r.rootSha256) || /^0+$/.test(r.rootSha256)
    || /^0+$/.test(r.runId) || /^0+$/.test(t.targetRef) || typeof t.host !== "string"
    || ["default", "root", "admin", "administrator", "superuser"].includes(t.principal)
    || !Array.isArray(r.keys) || r.keys.length !== 1 || typeof key !== "string" || !key.startsWith("public_scores:")
    || !spec || !fields(spec, 2) || spec.allScoresPublic !== true || !Array.isArray(spec.members)
    || spec.members.length < 1 || spec.members.length > 8) return false;
  const suffix = key.slice("public_scores:".length);
  const seen = new Set([suffix]);
  if (!scoreLabel(suffix)) return false;
  for (const item of spec.members) {
    if (!fields(item, 2) || !scoreLabel(item.name) || !scoreLabel(item.alias) || item.alias === item.name
      || seen.has(item.name) || seen.has(item.alias) || item.alias === t.id || t.host.split(".").includes(item.alias)
      || item.name === t.principal || item.alias === t.principal) return false;
    seen.add(item.name);
    seen.add(item.alias);
  }
  return true;
}

export function redisValid(t: RedisTarget) {
  const r = t.redis;
  const hash = r?.projection === "hashFlags";
  const set = r?.projection === "setMembers";
  const scores = r?.projection === "publicScores";
  const listed = hash || set || scores;
  return fields(t, listed ? 10 : 9) && !!r && fields(r, listed ? 7 : r.rootSha256 === undefined ? 5 : 6)
    && (scores ? isPublicScores(t) : !("publicScores" in r)
      && (set ? isPublicSet(t) : !("publicSet" in r) && (hash ? isPublicHash(t) : !("publicHash" in r) && !("classification" in t))))
    && (t.serverMajor === 7 || t.serverMajor === 8) && t.principal !== "default" && r.databaseIndex === 0
    && typeof r.runId === "string" && /^[a-f0-9]{40}$/.test(r.runId)
    && typeof r.serverVersion === "string" && /^[78]\.[0-9]{1,3}\.[0-9]{1,3}$/.test(r.serverVersion)
    && r.serverVersion.startsWith(String(t.serverMajor) + ".")
    && (r.rootSha256 === undefined || (typeof r.rootSha256 === "string" && /^[a-f0-9]{64}$/.test(r.rootSha256)))
    && Array.isArray(r.keys) && r.keys.length > 0 && r.keys.length <= 16
    && (listed || r.projection === "keys" || r.projection === "counters" || (r.projection === "boolean" && r.keys.length === 1))
    && new Set(r.keys).size === r.keys.length
    && r.keys.every((key) => typeof key === "string" && key.length <= 128 && key.split(":").every(identifier));
}
