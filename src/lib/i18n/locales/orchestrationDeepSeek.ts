export const deepSeekEN = {
  deepSeekAccount: "Choose a signed DeepSeek API account for one text request with a fixed spending cap. The DeepSeek CLI preset uses a separate login.",
  deepSeekPlan: "On Linux, the paired Taomni CLI can submit just the objective and model settings to DeepSeek. Review the entire request before sending. Thinking, tools and follow-ups are disabled. Review the answer within five minutes. The signed invoice determines the charge.",
  deepSeekStale: "Access to this DeepSeek account has changed. Select the agent again after unlocking the Vault.",
  deepSeekConsent: "Send the displayed text once to DeepSeek with thinking disabled. Each new question needs its own plan, approval and spending limit.",
  deepSeekStreamReview: "DeepSeek will stream the answer to Taomni. You will see it only after the final token counts and the end of the stream are verified. The CLI receives a receipt only.",
  deepSeekStreamProgress: "Checked {bytes} bytes from DeepSeek. Waiting for the complete answer, token counts and end of the stream.",
  deepSeekAnswer: "DeepSeek answer",
};

export const deepSeekZHCN = {
  deepSeekAccount: "请选择已签名的 DeepSeek API 账户。每次仅发送一条文本请求，并设置明确的费用上限。DeepSeek CLI 预设使用独立登录。",
  deepSeekPlan: "在 Linux 上，配对的 Taomni CLI 仅向 DeepSeek 发送任务目标和模型设置。发送前请核对完整请求。已关闭深度思考、工具和追问。请在五分钟内复核回答，费用以签名账单为准。",
  deepSeekStale: "DeepSeek 账户访问权限已变更。请解锁凭据库后重新选择 Agent。",
  deepSeekConsent: "仅向 DeepSeek 发送一次所示文本，并关闭深度思考。每个新问题都需单独制定计划、审批和设定费用上限。",
  deepSeekStreamReview: "DeepSeek 将把回答分段发送给 Taomni。核对最终用量和结束标记后，才会显示完整回答。CLI 仅收到回执。",
  deepSeekStreamProgress: "已检查来自 DeepSeek 的 {bytes} 字节，正在等待完整回答、最终用量和结束标记。",
  deepSeekAnswer: "DeepSeek 回答",
};
