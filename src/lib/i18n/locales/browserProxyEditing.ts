/** Shared shape for the browser proxy editor, its stored-route hints and discard protection. */
export const browserProxyEn = {
  networkCustomEdit: "Edit custom proxy…",
  networkCustomConfigured: "Custom proxy configured",
  networkCustomUnset: "No custom proxy configured yet",
  networkAppEnabled: "Application proxy enabled.",
  networkAppDisabled: "Application proxy disabled.",
  networkAppIncomplete: "Application proxy configuration incomplete.",
  networkAppUnknown: "Could not read the application proxy.",
  networkAppTestHint: "Test the application proxy from Network settings.",
  proxyStatusIdle: "Not tested yet.",
  proxyPasswordPending: "Store or clear the password in Manual mode before saving these proxy settings.",
  proxyDirtyDiscardTitle: "Discard proxy changes?",
  proxyDirtyDiscardBody: "Your proxy edits have not been saved. Close without saving?",
  proxyDirtyDiscard: "Discard changes",
  proxyDirtyKeepEditing: "Keep editing",
};

export const browserProxyZhCN = {
  networkCustomEdit: "编辑自定义代理…",
  networkCustomConfigured: "已配置自定义代理",
  networkCustomUnset: "尚未配置自定义代理",
  networkAppEnabled: "应用代理已启用。",
  networkAppDisabled: "应用代理未启用。",
  networkAppIncomplete: "应用代理配置不完整。",
  networkAppUnknown: "无法读取应用代理配置。",
  networkAppTestHint: "可在「网络」设置中检查应用代理。",
  proxyStatusIdle: "尚未检查。",
  proxyPasswordPending: "请先在手动模式下将已输入的密码存入密钥库或清空密码，再保存代理设置。",
  proxyDirtyDiscardTitle: "放弃代理修改？",
  proxyDirtyDiscardBody: "代理修改尚未保存，确定不保存并关闭？",
  proxyDirtyDiscard: "放弃修改",
  proxyDirtyKeepEditing: "继续编辑",
} satisfies Record<keyof typeof browserProxyEn, string>;
