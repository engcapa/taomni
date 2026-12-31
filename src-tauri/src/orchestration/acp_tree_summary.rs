//! Stable count-only receipts. Version one is the unchanged all-live tree.
//! Version two keeps closed objects separate from all actionable work.
//! Version three preserves the original hierarchy when the last child
//! has exited but directly owned tools or terminals still hold the slot.
use super::AcpActivity;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration) struct AcpTreeArchive {
    pub original_levels: u8,
    pub root: AcpActivity,
    pub total: AcpActivity,
}

fn archive<'de, D: serde::Deserializer<'de>>(raw: D) -> Result<Option<AcpTreeArchive>, D::Error> {
    use serde::Deserialize;
    AcpTreeArchive::deserialize(raw).map(Some)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration) struct AcpTreeSummary {
    pub version: u8,
    pub levels: u8,
    pub root: AcpActivity,
    pub total: AcpActivity,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "archive"
    )]
    pub closed: Option<AcpTreeArchive>,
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
            closed: None,
        }
    }
}

fn size(data: AcpActivity) -> u64 {
    u64::from(data.terminals) + u64::from(data.tool_calls) + u64::from(data.subagents)
}

fn fits(part: AcpActivity, all: AcpActivity) -> bool {
    part.terminals <= all.terminals
        && part.tool_calls <= all.tool_calls
        && part.subagents <= all.subagents
        && part.other == 0
        && all.other == 0
}

fn topology(levels: u8, root: AcpActivity, total: AcpActivity) -> bool {
    root.reported
        && total.reported
        && (1..=32).contains(&size(total))
        && size(root) > 0
        && fits(root, total)
        && levels <= 4
        && u32::from(levels) <= total.subagents
        && if root.subagents == 0 {
            levels == 0 && root == total
        } else {
            levels > 0
                && (total.subagents == root.subagents) == (levels == 1)
                && total.subagents - root.subagents + 1 >= u32::from(levels)
        }
}

impl AcpTreeSummary {
    pub(in crate::orchestration) fn retired_root(self) -> Option<AcpActivity> {
        self.closed.map(|c| c.root).filter(|a| a.reported)
    }

    pub(in crate::orchestration) fn valid(self) -> bool {
        if !topology(self.levels, self.root, self.total) {
            return false;
        }
        let Some(closed) = self.closed else {
            return self.version == 1;
        };
        // The live root has no descendants in v3. At least one complete
        // branch was removed directly from it, and all of those children
        // must still be accounted for in the original topology.
        let supported = match self.version {
            2 => self.levels > 0,
            3 => {
                self.levels == 0
                    && self.root.subagents == 0
                    && closed.root.subagents > 0
                    && closed.original_levels > 0
            }
            _ => false,
        };
        if !supported
            || !closed.total.reported
            || !fits(closed.root, closed.total)
            || closed.root.reported != (size(closed.root) > 0)
            || size(closed.total) == 0
            || size(closed.total) + size(self.total) > 32
            || self.levels > closed.original_levels
            || u32::from(closed.original_levels - self.levels) > closed.total.subagents
        {
            return false;
        }
        // Values have already been bounded by the combined entity limit.
        let combine = |a: AcpActivity, b: AcpActivity| AcpActivity {
            reported: true,
            terminals: a.terminals + b.terminals,
            tool_calls: a.tool_calls + b.tool_calls,
            subagents: a.subagents + b.subagents,
            other: 0,
        };
        topology(
            closed.original_levels,
            combine(self.root, closed.root),
            combine(self.total, closed.total),
        )
    }
}
