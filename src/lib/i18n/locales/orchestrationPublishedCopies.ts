export const publishedCopiesEN = {
  publicationCopies: "Inspect the previous and rolling backups after publication",
  publicationCopiesScope: "Close every instance first. Use this only after all Agent files were published, while the original journal, instruction and staging are intact. Stop if write access was ever shared or the history is uncertain.",
  publicationCopiesCompare: "Check scope=published-copy, applied=false, committed=true, intentMatched=true, originalsMatched=true and activeMatched=true. Compare current.id, all three counts and every current.copies row with the original records. No numbered file can be changed here.",
  publicationCopiesCompanions: "Published companion count (current.publishedCompanions)",
  publicationCopiesIntent: "I checked the original restore instruction, both generations and the exact publication counts against independent records.",
  publicationCopiesBlocked: "PUBLISHED_COPIES_UNSAFE_OR_BUSY · Preview unavailable",
  publicationCopiesDenied: "Keep the files and the two original control documents. Check the account, locks, active databases, staging and both generations. Never recreate a missing instruction from current files.",
  publicationCopiesMembers: "I verified every numbered file, active database and companion, and the exact byte count and review for this row.",
  publicationCopiesJournal: "I checked the committed journal and original instruction for this restore, including the full order of publication.",
  publicationCopiesApplied: "Only this backup file was protected. Repeat --agent-published-copies and verify the row no longer has a review. Preserve the journal, instruction, staging and every backup.",
  publicationCopiesVerified: "Check every row again and confirm current.remainingCopyChanges=0. Use --agent-published-members separately for the numbered files. Complete all recovery checks before reopening Taomni.",
};

export const publishedCopiesZHCN: typeof publishedCopiesEN = {
  publicationCopies: "检查发布完成后的前一代备份和滚动备份",
  publicationCopiesScope: "请先关闭所有实例。仅在 Agent 文件全部发布、原日志、恢复指令及暂存目录均完整时使用。若曾共享写入权限或历史不明，请停止。",
  publicationCopiesCompare: "确认 scope=published-copy、applied=false、committed=true、intentMatched=true、originalsMatched=true 和 activeMatched=true。对照独立原始记录核实 current.id、三项计数及 current.copies 的每一项。此处无法修改编号文件。",
  publicationCopiesCompanions: "已发布的配套文件数（current.publishedCompanions）",
  publicationCopiesIntent: "我已对照独立记录核实原恢复指令、两代备份及每项发布计数。",
  publicationCopiesBlocked: "PUBLISHED_COPIES_UNSAFE_OR_BUSY · 无法预览",
  publicationCopiesDenied: "保留所有文件以及原日志和恢复指令。检查账户、占用情况、现用数据库、暂存目录和两代备份。不得根据现有文件重建缺失的恢复指令。",
  publicationCopiesMembers: "我已核实所有编号文件、现用数据库和配套文件，并核对所选项的字节数和专属复核凭据。",
  publicationCopiesJournal: "我已核实本次恢复的原提交日志和恢复指令，包括完整的发布次序。",
  publicationCopiesApplied: "仅本次选中的备份文件已受保护。请再次运行 --agent-published-copies，核实该项已无复核凭据。保留日志、恢复指令、暂存目录和所有备份。",
  publicationCopiesVerified: "重新核实所有记录并确认 current.remainingCopyChanges=0，再用 --agent-published-members 单独核实编号文件。完成所有恢复检查后才可重新打开 Taomni。",
};
