//! Stable, count-only receipt. An actual inspection always consults the
//! current actor and does not reconstruct a control from these counts.
use super::AcpActivity;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration) struct AcpTreeSummary {
    pub version: u8,
    pub levels: u8,
    pub root: AcpActivity,
    pub total: AcpActivity,
}

impl Default for AcpTreeSummary {
    fn default() -> Self {
        let empty = AcpActivity {
            reported: true,
            ..Default::default()
        };
        Self {
            version: 1,
            levels: 0,
            root: empty,
            total: empty,
        }
    }
}

impl AcpTreeSummary {
    pub(in crate::orchestration) fn valid(self) -> bool {
        let size = |data: AcpActivity| {
            u64::from(data.terminals) + u64::from(data.tool_calls) + u64::from(data.subagents)
        };
        self.version == 1
            && self.root.reported
            && self.total.reported
            && self.root.other == 0
            && self.total.other == 0
            && (1..=32).contains(&size(self.total))
            && size(self.root) > 0
            && self.root.terminals <= self.total.terminals
            && self.root.tool_calls <= self.total.tool_calls
            && self.root.subagents <= self.total.subagents
            && self.levels <= 4
            && u32::from(self.levels) <= self.total.subagents
            && if self.root.subagents == 0 {
                self.levels == 0 && self.root == self.total
            } else {
                self.levels > 0
                    && (self.total.subagents == self.root.subagents) == (self.levels == 1)
                    && self.total.subagents - self.root.subagents + 1 >= u32::from(self.levels)
            }
    }
}
