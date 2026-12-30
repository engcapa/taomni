import { catalogSelection, type Selection } from "./catalogSelection";
import { hbaseFlagsAction, validHbaseFlags, type HbaseFlagsTarget } from "./databaseSession";
import { checkAssignment, flagAssignment } from "./hbaseFlagsTarget";
import { fields } from "./workerOperation";

export type HbaseFlagsScope = Selection<HbaseFlagsTarget>;
interface Consent {
  exactAuthority: boolean;
  exactProjection: boolean;
}

export const hbaseFlags = catalogSelection<HbaseFlagsTarget, Consent>({
  action: hbaseFlagsAction,
  subscriber: "flagsOwner",
  reference: "flagsTarget",
  evidence: "acknowledgeFlags",
  valid: validHbaseFlags,
  verify: checkAssignment,
  pins(target) {
    return [target.classification, target.scopeSha256, ...flagAssignment(target)];
  },
  confirm({ owner, target }, check) {
    if (!fields(check, 2) || check.exactAuthority !== true || check.exactProjection !== true) throw new Error();
    return {
      confirmed: true, publicFlagsOnly: true, useVaultServiceToken: true, serviceSideLogin: true,
      independentReads: true, flagsOwner: owner, targetRef: target.targetRef, scopeSha256: target.scopeSha256,
      hbaseFlags: { ...target.hbaseFlags, cells: target.hbaseFlags.cells.map((item) => ({ ...item })) },
    };
  },
});
