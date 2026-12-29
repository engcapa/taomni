export const safetyEN = {
  windowsSafetyCopyReview: "Windows could not verify the previous Agent safety copy. Keep the archive and any pending restore. Close all Taomni instances, make a secure backup and use the matching CLI to preview permissions.",
  windowsSafetyCopyScope: "Use --agent-safety-copy separately. Check changeBackupsDirectory, changeSafetyDirectory, changeFiles and stagedIntent. The two folders are backups and its pre_restore_safety_copy folder. Changing their permissions also restricts future inheritance. Only the listed Agent files can change.",
  windowsSafetyCopyConfirm: "Confirm only the changes you reviewed with --confirm-review <review> before --json. Preview again before restarting. Leave restore journals in place. If others could write to the files, recover from a trusted backup.",
  windowsSafetyCopyOptional: "For a restore blocked by an old Agent safety copy, review it separately with --agent-safety-copy. Check both folder changes and the Agent files. Keep any pending restore or journal.",
  agentRestoreReview: "This archive contains Agent history. Confirm in this window within five minutes. After changing the archive or locking the Vault, cancel and reopen it to review the current contents.",
  agentRestoreReviewChanged: "The Agent archive or its review changed. Cancel and open the archive again. Check its contents before confirming.",
  agentRestoreMainRequired: "Review this Agent archive in the main desktop window with the Vault unlocked. Close other instances using this profile and try again.",
  agentRestorePending: "A previous restore may still be pending. Keep its files and recovery journal. Resolve the previous restore before trying again.",
  agentRestoreUnsafe: "The previous Agent safety copy could not be verified. Keep the recovery files. Check their owner, permissions and links before trying again.",
};

export const safetyZHCN: typeof safetyEN = {
  windowsSafetyCopyReview: "Windows 无法核验上一次 Agent 安全副本。请保留归档和待恢复资料，关闭全部 Taomni 实例，妥善备份后用配套 CLI 预览权限。",
  windowsSafetyCopyScope: "请单独使用 --agent-safety-copy，核对 changeBackupsDirectory、changeSafetyDirectory、changeFiles 和 stagedIntent。两个目录是 backups 和其中的 pre_restore_safety_copy。收紧目录权限也会限制后续新建文件的继承权限。文件只涉及列出的 Agent 数据。",
  windowsSafetyCopyConfirm: "确认已核对的变更时，在 --json 前加 --confirm-review <review>。重启前再预览一次。请保留恢复日志。如果其他用户曾能写入这些文件，请从可信备份恢复。",
  windowsSafetyCopyOptional: "若旧 Agent 安全副本阻碍恢复，可单独用 --agent-safety-copy 预览。核对两个目录和 Agent 文件的权限变更，保留待恢复资料和日志。",
  agentRestoreReview: "此归档包含 Agent 历史。请在当前窗口五分钟内确认。归档发生变化或 Vault 锁定后，请取消并重新打开归档，核对最新内容。",
  agentRestoreReviewChanged: "Agent 归档或复核已变化。请取消并重新打开归档，核对内容后再确认。",
  agentRestoreMainRequired: "请在桌面主窗口解锁 Vault 后复核此 Agent 归档。关闭使用同一配置的其他实例后重试。",
  agentRestorePending: "上次恢复可能仍待处理。请保留原始资料和恢复日志，处理完上次恢复后再重试。",
  agentRestoreUnsafe: "上一次 Agent 安全副本未通过核验。请保留恢复资料，检查其属主、权限与链接后再试。",
};
