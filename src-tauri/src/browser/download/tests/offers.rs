use super::*;

#[test]
fn choose_outcome_defaults_are_empty() {
    let outcome = ChooseOutcome::default();
    assert!(outcome.task_id.is_none());
    assert!(outcome.reused_task_id.is_none());
    assert!(!outcome.cancelled);
    assert_eq!(default_owner(), "main");
}
