//! Immutable Diff review snapshots, multi-line anchors, batch send, and re-anchoring (O7 / §7 / TASK-13).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DiffSide {
    Base,
    Modified,
    File,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReviewCommentState {
    Draft,
    Sent,
    Outdated,
    Resolved,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewAnchor {
    pub snapshot_id: String,
    pub revision: u32,
    pub base_blob: String,
    pub reviewed_blob: String,
    pub file_path: String,
    pub side: DiffSide,
    pub start_line: usize,
    pub end_line: usize,
    pub anchored_lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RemapOutcome {
    /// Unique exact match found in new revision.
    Remapped { start_line: usize, end_line: usize },
    /// Content changed or ambiguous duplicate blocks exist -> must mark outdated for manual review (O7).
    Outdated { reason: String },
}

/// Remap a review anchor from `old_lines` to `new_lines` (O7).
/// - Shifts cleanly when an identical unique block moved (e.g., insertion above).
/// - Marks `Outdated` when the anchored lines were edited OR when multiple identical candidate blocks exist.
pub fn remap_review_anchor(
    anchor: &ReviewAnchor,
    old_lines: &[String],
    new_lines: &[String],
) -> RemapOutcome {
    if anchor.side == DiffSide::File {
        return RemapOutcome::Remapped {
            start_line: 1,
            end_line: 1,
        };
    }
    if anchor.start_line == 0 || anchor.end_line < anchor.start_line {
        return RemapOutcome::Outdated {
            reason: "invalid_line_range".into(),
        };
    }
    let block = if !anchor.anchored_lines.is_empty() {
        anchor.anchored_lines.clone()
    } else {
        let s = anchor.start_line.saturating_sub(1);
        let e = anchor.end_line.min(old_lines.len());
        if s >= e {
            return RemapOutcome::Outdated {
                reason: "range_out_of_bounds".into(),
            };
        }
        old_lines[s..e].to_vec()
    };

    let len = block.len();
    if len == 0 || len > new_lines.len() {
        return RemapOutcome::Outdated {
            reason: "block_removed_or_truncated".into(),
        };
    }

    let mut matches = Vec::new();
    for idx in 0..=new_lines.len() - len {
        if new_lines[idx..idx + len] == block[..] {
            matches.push(idx + 1);
        }
    }
    match matches.len() {
        0 => RemapOutcome::Outdated {
            reason: "anchored_lines_modified".into(),
        },
        1 => RemapOutcome::Remapped {
            start_line: matches[0],
            end_line: matches[0] + len - 1,
        },
        _ => RemapOutcome::Outdated {
            reason: "ambiguous_duplicate_blocks".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    fn make_anchor(start: usize, end: usize, anchored: &[&str]) -> ReviewAnchor {
        ReviewAnchor {
            snapshot_id: "snap-r1".into(),
            revision: 1,
            base_blob: "b1".into(),
            reviewed_blob: "r1".into(),
            file_path: "src/payments/callback.ts".into(),
            side: DiffSide::Modified,
            start_line: start,
            end_line: end,
            anchored_lines: lines(anchored),
        }
    }

    #[test]
    fn unique_block_shifts_by_one_on_insertion_above() {
        let old = lines(&[
            "fn a() {",
            "  key: event.id,",
            "  amount: event.amount,",
            "}",
        ]);
        let new = lines(&[
            "// inserted comment",
            "fn a() {",
            "  key: event.id,",
            "  amount: event.amount,",
            "}",
        ]);
        let anchor = make_anchor(2, 3, &["  key: event.id,", "  amount: event.amount,"]);
        assert_eq!(
            remap_review_anchor(&anchor, &old, &new),
            RemapOutcome::Remapped {
                start_line: 3,
                end_line: 4
            }
        );
    }

    #[test]
    fn modified_block_marks_outdated() {
        let old = lines(&["  key: event.id,", "  amount: event.amount,"]);
        let new = lines(&["  key: scopedKey(event),", "  amount: event.amount,"]);
        let anchor = make_anchor(1, 2, &["  key: event.id,", "  amount: event.amount,"]);
        assert_eq!(
            remap_review_anchor(&anchor, &old, &new),
            RemapOutcome::Outdated {
                reason: "anchored_lines_modified".into()
            }
        );
    }

    #[test]
    fn duplicate_identical_blocks_require_manual_confirmation() {
        let old = lines(&["return ok();", "middle();", "return ok();"]);
        let new = lines(&["// top", "return ok();", "middle();", "return ok();"]);
        let anchor = make_anchor(1, 1, &["return ok();"]);
        assert_eq!(
            remap_review_anchor(&anchor, &old, &new),
            RemapOutcome::Outdated {
                reason: "ambiguous_duplicate_blocks".into()
            }
        );
    }
}
