// committed_layout::roles assigns ordinals in sorted order before
// checking existence. Skipped companions keep their original positions.
export const retainedAgentRoles = [
  ["primary", "orchestration.db"],
  ["journal", "orchestration.db-journal"],
  ["shm", "orchestration.db-shm"],
  ["wal", "orchestration.db-wal"],
] as const;
