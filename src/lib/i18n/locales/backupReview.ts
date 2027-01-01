const en = {
  title: "Verify legacy backup",
  notice: "Legacy Browser data is the only content in this backup. Taomni can verify the archive. Your data will stay in place and the app will stay open.",
  name: "Type the archive name {name} to verify the backup.",
  passwordHint: "Enter your current Vault master password to authorize verification.",
  passwordPlaceholder: "Current Vault master password",
  oneFile: "1 file",
  confirm: "Verify backup",
  verifying: "Checking the archive. Keep this window open until verification finishes.",
  staging: "Preparing the restore. Keep this window open until this step finishes.",
  busy: "A backup is being checked. Wait for it to finish before trying again.",
  verifiedTitle: "Backup verified",
  verified: "Backup verified. No files changed. Legacy Browser data was not imported.",
  close: "Close",
  uncertain: "Taomni could not confirm the result for this backup. Automatic restart has stopped. Close this review and check the archive before continuing.",
  verifyFailed: "Taomni could not verify the archive. Check the file and try again.",
  stageFailed: "Taomni could not prepare the restore. Check the archive and available disk space, then try again.",
};

const zhCN: Record<keyof typeof en, string> = {
  title: "验证旧版备份",
  notice: "此备份仅含旧版浏览器数据。Taomni 可以验证备份，不会导入数据、改动现有文件或重启应用。",
  name: "输入归档名 {name} 以验证备份。",
  passwordHint: "请输入当前保险箱主密码以授权验证。",
  passwordPlaceholder: "当前保险箱主密码",
  oneFile: "1 个文件",
  confirm: "验证备份",
  verifying: "正在检查备份，请保持窗口打开，等待验证完成。",
  staging: "正在准备恢复，请保持窗口打开，等待此步骤完成。",
  busy: "正在检查另一份备份，请在完成后重试。",
  verifiedTitle: "备份已验证",
  verified: "备份已验证，未更改任何文件，未导入旧版浏览器数据。",
  close: "关闭",
  uncertain: "无法确认这份备份的处理结果，已停止自动重启。请关闭此窗口并重新检查备份后再继续。",
  verifyFailed: "无法验证备份，请检查归档文件后重试。",
  stageFailed: "无法准备恢复，请检查备份文件和可用磁盘空间后重试。",
};

export const backupReviewMessages = { en, zhCN };
