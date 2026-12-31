//! Test protocol selection and observable controls after the process switch.
use super::*;

impl Scenario {
    pub(super) fn objective(self, followup: bool, drift: bool) -> String {
        let scenario = match self {
            Self::Foreground => {
                return match (followup, drift) {
                    (true, true) => "RESIDENT_FAIL_REPLAY",
                    (true, false) => "RESIDENT_SECOND",
                    (false, true) => "FAIL_REPLAY",
                    (false, false) => "reconnect",
                }
                .into();
            }
            Self::Direct => "BACKGROUND",
            Self::History => "HISTORY_BACKGROUND",
            Self::Tree => "TREE_BACKGROUND",
            Self::TreeHistory => "ARCHIVED_TREE_BACKGROUND",
            Self::RootHistory => "ROOT_ARCHIVED_TREE_BACKGROUND",
        };
        let prefix = if followup { "RESIDENT_" } else { "" };
        let suffix = if drift { "_DRIFT" } else { "" };
        format!("{prefix}{scenario}{suffix}")
    }

    pub(super) fn verify_tree(self, task: &Value, fresh: &Value, counts: &Value) {
        if matches!(self, Self::Tree | Self::TreeHistory | Self::RootHistory) {
            let summary = &task["acpRecoveredTree"];
            if matches!(self, Self::RootHistory) {
                self.verify_direct(summary, fresh, counts);
                return;
            }
            if matches!(self, Self::TreeHistory) {
                let closed = json!({"originalLevels":3,
            "total":{"reported":true,"terminals":2,"toolCalls":1,"subagents":1,"other":0},
            "root":{"reported":true,"terminals":1,"toolCalls":0,"subagents":0,"other":0}});
                assert_eq!(summary["closed"], closed);
                assert_eq!(fresh["tree"]["closed"], closed);
                assert_eq!(summary["version"], 2);
                assert_eq!(fresh["tree"]["version"], 2);
            }
            assert_eq!(summary["levels"], 2);
            assert_eq!(&summary["root"], counts);
            assert_eq!(
                summary["total"],
                json!({"reported":true,"terminals":2,"toolCalls":2,"subagents":2,"other":0})
            );
            assert_eq!(fresh["tree"]["nodes"][3]["parent"], 3);
            assert_eq!(fresh["tree"]["nodes"][4]["parent"], 4);
            assert_eq!(fresh["items"][4]["kind"], "terminal");
        } else {
            assert!(task["acpRecoveredTree"].is_null());
            assert!(fresh["tree"].is_null());
        }
    }

    fn verify_direct(self, summary: &Value, fresh: &Value, counts: &Value) {
        let closed = json!({
            "originalLevels":3,
            "total":{"reported":true,"terminals":3,"toolCalls":2,"subagents":3,"other":0},
            "root":{"reported":true,"terminals":1,"toolCalls":0,"subagents":1,"other":0}
        });
        assert_eq!(
            summary,
            &json!({"version":3,"levels":0,"root":counts,"total":counts,"closed":closed})
        );
        assert_eq!(
            fresh["tree"],
            json!({
              "version":3, "closed":closed, "nodes":[
               {"ordinal":1,"parent":0,"kind":"terminal","mode":"ready"},
               {"ordinal":2,"parent":0,"kind":"toolCall","mode":"ready"}
              ]
            })
        );
        assert_eq!(fresh["items"][1]["kind"], "toolCall");
        assert_eq!(fresh["items"][1]["ordinal"], 2);
        assert_eq!(fresh["items"][1]["parent"], 0);
    }
}
