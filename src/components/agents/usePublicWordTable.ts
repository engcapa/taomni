import { publicWordTable } from "../../lib/orchestration/localPlan";
import {
  approveWord, checkWord, chooseWord, dismissWord, publicWordArea, reviewWord, revokeWord, wordHistory,
  type ChosenWord, type WordDisclosure,
} from "../../lib/orchestration/publicWordTable";
import { useDisclosureOwner, type DisclosureTask } from "./useDisclosureOwner";
import { useDisclosureSession } from "./useDisclosureSession";

export type WordTask = DisclosureTask;
type Selection = { table: string; range: string };

export function useWordOwner(props: WordTask) {
  return useDisclosureOwner(props, publicWordTable);
}

export function usePublicWordTable(props: WordTask & { subscriptionId: string }) {
  const session = useDisclosureSession<ChosenWord, WordDisclosure, Selection, "table">(props, {
    action: publicWordTable,
    first: "table",
    empty: { table: "", range: "" },
    valid: (file, { range, table }) => !!publicWordArea(range, file.file.tables[Number(table) - 1]),
    choose: chooseWord,
    review: (b, file, { table, range }) => reviewWord(b, file, Number(table), range),
    check: checkWord,
    approve: approveWord,
    dismiss: dismissWord,
    history: wordHistory,
    revoke: revokeWord,
  });
  return {
    ...session, ...session.selectionValue,
    chooseTable(next: string) { session.edit({ table: next, range: "" }); },
    editRange(next: string) { session.edit({ ...session.selectionValue, range: next }); },
  };
}
