export const loginSeriesEN = {
  loginSeriesTitle: "Schedule consecutive login revisions",
  loginSeriesHelp: "Check two to seven revisions in order. To stop earlier, clear a revision and all later ones will be cleared. For one revision, use the single replacement above.",
  loginSeriesCount: "Selected {count} of {total}",
  loginSeriesReview: "Review selected revisions",
  loginSeriesScheduled: "Approved {at} · {count} remaining",
  loginSeriesVerify: "The remaining signatures match. Each change still requires a fresh check at expiry.",
  loginSeriesChanged: "The remaining signatures could not be verified. New dispatches will stop at expiry if the checks fail.",
  loginSeriesCancel: "Cancel remaining revisions",
  loginSeriesDecision: "Schedule these revisions for {provider}?\n\nCurrent login · {current}\n\n{windows}\n\nEvery change requires all remaining signatures to match. A missing or missed period stops new dispatches. Existing dispatches keep their original login.",
  loginSeriesWithdraw: "Cancel all remaining revisions for {provider} · {account}?\n\nApproved {at}\n{windows}\n\nThis leaves the current login unchanged. You may need a new approval before expiry to keep dispatching tasks.",
};

export const loginSeriesZHCN: typeof loginSeriesEN = {
  loginSeriesTitle: "预约连续生效的登录版本",
  loginSeriesHelp: "按顺序勾选 2 至 7 个版本。取消其中一项也会清除之后的选择。只预约一项时，请使用上方的单次预约。",
  loginSeriesCount: "已选 {count} 项，共 {total} 项",
  loginSeriesReview: "复核所选版本",
  loginSeriesScheduled: "原批准时间 {at} · 剩余 {count} 项",
  loginSeriesVerify: "剩余版本的签名相符。每次到期切换时仍会重新验证。",
  loginSeriesChanged: "无法核实剩余版本的签名。若到期时仍未通过检查，将停止新派发。",
  loginSeriesCancel: "撤销剩余预约",
  loginSeriesDecision: "要为 {provider} 预约以下版本吗？\n\n当前登录 · {current}\n\n{windows}\n\n每次切换都须重新核对所有剩余签名。缺失或错过任一有效期将停止新派发。已有任务继续使用原登录。",
  loginSeriesWithdraw: "要撤销 {provider} · {account} 的全部剩余预约吗？\n\n原批准时间 {at}\n{windows}\n\n当前登录不会更改。到期后若要继续派发任务，可能需要重新批准。",
};
