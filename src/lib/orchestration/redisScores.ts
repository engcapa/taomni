// Reuse the current task, route and subscriber ticket. The ordered source
// and disclosure names are separate, even for a single approved score.
import { catalogSelection, type Selection } from "./catalogSelection";
import { redisScoresAction, validPublicScores, type PublicScoresTarget } from "./databaseSession";
import { fields } from "./workerOperation";

export type RedisScoresScope = Selection<PublicScoresTarget>;

interface Consent {
  exactAuthority: boolean;
  exactProjection: boolean;
  approvedNames?: readonly string[];
}

function members(target: PublicScoresTarget) {
  return target.redis.publicScores.members.map((row) => row.alias);
}

const policy = catalogSelection<PublicScoresTarget, Consent>({
  action: redisScoresAction,
  valid: validPublicScores,
  subscriber: "scoreOwner",
  reference: "publicScoresTarget",
  evidence: "acknowledgePublicScores",
  pins(target) {
    const r = target.redis;
    return [
      target.classification, target.serverMajor, r.projection, r.serverVersion, r.runId, r.rootSha256,
      r.databaseIndex, r.keys[0], ...r.publicScores.members.flatMap((row) => [row.name, row.alias]),
    ];
  },
  confirm({ owner, target }, consent) {
    const rows = target.redis.publicScores.members;
    const names = consent?.approvedNames;
    if (!fields(consent, 3) || consent.exactAuthority !== true || consent.exactProjection !== true
      || !Array.isArray(names) || rows.length !== names.length
      || rows.some((row, index) => names[index] !== row.alias)) throw new Error();
    return {
      confirmed: true, scoreOwner: owner, allScoresPublic: true, aliasesOnly: true,
      targetRef: target.targetRef, key: target.redis.keys[0],
      members: rows.map(({ name, alias }) => ({ name, alias })),
    };
  },
});

export const redisScores = {
  action: redisScoresAction,
  members,
  list: policy.list,
  prepare: policy.prepare,
  discard: policy.discard,
  start: policy.start,
  startReceipt: policy.startReceipt,
} as const;
