//! Startup policy is evaluated only for the original ordinary main mount;
//! no background group or private/remote environment can restore implicitly.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartupMode {
    #[default]
    Ask,
    NewTab,
    AutoRestore,
    ChooseIdentity,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Choose,
    Defer,
    Restore,
    Blocked,
}
pub fn decide(
    mode: StartupMode,
    ordinary_initial: bool,
    blank: bool,
    pending: bool,
    unlocked: bool,
    isolated: bool,
    route_ready: bool,
) -> Effect {
    if !ordinary_initial || !blank {
        return Effect::None;
    }
    match mode {
        StartupMode::ChooseIdentity => Effect::Choose,
        StartupMode::Ask => Effect::None,
        _ if !pending => Effect::None,
        StartupMode::NewTab => Effect::Defer,
        StartupMode::AutoRestore if unlocked && isolated && route_ready => Effect::Restore,
        StartupMode::AutoRestore => Effect::Blocked,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restore_requires_all_three_real_gates() {
        for v in [false, true] {
            for i in [false, true] {
                for r in [false, true] {
                    assert_eq!(
                        decide(StartupMode::AutoRestore, true, true, true, v, i, r),
                        if v && i && r {
                            Effect::Restore
                        } else {
                            Effect::Blocked
                        }
                    );
                }
            }
        }
    }
    #[test]
    fn choices_do_not_load_other_tabs() {
        for m in [
            StartupMode::Ask,
            StartupMode::NewTab,
            StartupMode::ChooseIdentity,
            StartupMode::AutoRestore,
        ] {
            assert_eq!(decide(m, false, true, true, true, true, true), Effect::None);
            assert_eq!(decide(m, true, false, true, true, true, true), Effect::None);
        }
        assert_eq!(
            decide(
                StartupMode::ChooseIdentity,
                true,
                true,
                false,
                false,
                false,
                false
            ),
            Effect::Choose
        );
        assert_eq!(
            decide(StartupMode::NewTab, true, true, true, false, false, false),
            Effect::Defer
        );
        assert_eq!(
            decide(
                StartupMode::AutoRestore,
                true,
                true,
                false,
                true,
                true,
                true
            ),
            Effect::None
        );
    }
}
