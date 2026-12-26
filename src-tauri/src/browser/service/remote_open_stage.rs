//! Non-sensitive stage markers for diagnosing a stalled, isolated hosted QA
//! window. No request values, endpoint, window handle, policy, or person data
//! can be supplied. The shipping application never emits them.

#[derive(Debug, Clone, Copy)]
pub(crate) enum RemoteOpenStage {
    ActorRequested,
    ActorReady,
    BuildingInertHost,
    InertHostReady,
    WorkerStarted,
    MeasuringHost,
    AcquiringApplicationDatabase,
    MountingIsolatedActor,
    ActorMounted,
    ApplyingLayout,
    NavigatingControlledContent,
    CoreAcceptedNavigation,
    FocusingHost,
    ReturningResult,
}

impl RemoteOpenStage {
    pub(crate) fn record(self, app: &tauri::AppHandle) {
        if app.config().identifier == crate::QA_APP_ID {
            log::info!(target: "taomni::qa::remote_browser", "remote browser stage: {self:?}");
        }
    }
}
