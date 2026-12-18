use crate::store::AppStateSnapshot;
use perroute_core::model::RoutingMode;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OfflinePolicy {
    Direct,
    Split,
    Global,
}

impl OfflinePolicy {
    pub(crate) fn for_state(state: &AppStateSnapshot) -> Self {
        match (state.kill_switch, state.mode) {
            (true, RoutingMode::GlobalStrict) => Self::Global,
            (true, RoutingMode::SplitPerApp) if !state.apps.is_empty() => Self::Split,
            _ => Self::Direct,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perroute_core::model::AppTarget;

    #[test]
    fn offline_scope_depends_only_on_mode_selection_and_switch() {
        let mut s = AppStateSnapshot::default();
        assert!(!s.kill_switch);
        for selected in [false, true] {
            if selected {
                s.apps.push(AppTarget {
                    identifier: "Gemini".into(),
                    display_name: "Gemini".into(),
                    server_id: None,
                });
            }
            for enabled in [false, true] {
                s.kill_switch = enabled;
                s.mode = RoutingMode::GlobalStrict;
                assert_eq!(
                    OfflinePolicy::for_state(&s),
                    if enabled {
                        OfflinePolicy::Global
                    } else {
                        OfflinePolicy::Direct
                    }
                );
                s.mode = RoutingMode::SplitPerApp;
                assert_eq!(
                    OfflinePolicy::for_state(&s),
                    if enabled && selected {
                        OfflinePolicy::Split
                    } else {
                        OfflinePolicy::Direct
                    }
                );
            }
        }
    }
}
