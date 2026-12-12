//! Request execution and ordered calls back to the single application coordinator.
use super::{AppUpdate, Completed};
use crate::ApiClient;
use std::future::Future;
use tokio::{
    sync::watch,
    task::{AbortHandle, JoinSet},
};

pub(crate) enum Effect {
    Update(AppUpdate),
    DurationChanged {
        audio_id: i32,
        duration: Option<std::time::Duration>,
    },
    Connect,
    RefreshLibrary,
    RefreshPlaylists,
    StartPlaybackStream,
    Assignment(crate::models::PlaybackAssignment),
    CurrentVolume,
    TrackVolumeChanged {
        audio_id: i32,
        percent: Option<u8>,
    },
    QueueAction(crate::view_models::QueueAction),
    QueueClosed,
    ReconcileMedia,
    DeferAssignment(crate::models::PlaybackAssignment),
    AssignmentHistory,
    SelectPlayingTrack {
        audio_id: Option<i32>,
        playlist_item_id: Option<i32>,
    },
    RememberDuration {
        audio_id: i32,
        duration: Option<std::time::Duration>,
    },
    ResetDiscord,
    UpdateDiscord,
    RefreshQueue,
    CancelAudio,
    AssignWorker,
    Download(crate::playback::Download),
    PlayerCommand(crate::playback::Command),
    RefreshOpenPlaylist,
    Selection,
    FinishVolume,
    AdvanceMedia(bool),
    PlaylistPlayback(crate::view_models::queue::PlaylistPlayback),
    TogglePlayback,
    RememberDates(Vec<(i32, i64)>),
}
pub(crate) struct Workflow<'a> {
    pub(crate) api: Option<ApiClient>,
    pub(crate) tasks: &'a mut JoinSet<Completed>,
    pub(crate) cancel: &'a watch::Sender<bool>,
    pub(crate) effects: Vec<Effect>,
}
pub(crate) fn spawn_cancellable(
    tasks: &mut JoinSet<Completed>,
    cancel: &watch::Sender<bool>,
    future: impl Future<Output = Completed> + Send + 'static,
) -> AbortHandle {
    let mut cancel = cancel.subscribe();
    tasks.spawn(async move {
        tokio::select! {
            result = future => result,
            _ = cancel.wait_for(|value| *value) => Completed::Cancelled,
        }
    })
}

impl Workflow<'_> {
    pub(crate) fn emit(&mut self, update: AppUpdate) {
        self.effects.push(Effect::Update(update));
    }
    pub(crate) fn effect(&mut self, effect: Effect) {
        self.effects.push(effect);
    }
    pub(crate) fn task(
        &mut self,
        future: impl Future<Output = Completed> + Send + 'static,
    ) -> AbortHandle {
        spawn_cancellable(self.tasks, self.cancel, future)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[tokio::test]
    async fn cancellation_drops_inflight_resources_and_ready_work_keeps_its_result() {
        struct Resource(Arc<AtomicBool>);
        impl Drop for Resource {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let mut tasks = JoinSet::new();
        let (cancel, _receiver) = watch::channel(false);
        let dropped = Arc::new(AtomicBool::new(false));
        let resource = Resource(dropped.clone());
        let (entered, ready) = tokio::sync::oneshot::channel();
        let mut work = Workflow {
            api: None,
            tasks: &mut tasks,
            cancel: &cancel,
            effects: Vec::new(),
        };
        let handle = work.task(async move {
            let _resource = resource;
            entered.send(()).unwrap();
            std::future::pending().await
        });
        ready.await.unwrap();
        cancel.send(true).unwrap();
        assert!(matches!(
            tasks.join_next().await.unwrap().unwrap(),
            Completed::Cancelled
        ));
        assert!(handle.is_finished());
        assert!(dropped.load(Ordering::SeqCst));
        cancel.send(false).unwrap();
        let mut work = Workflow {
            api: None,
            tasks: &mut tasks,
            cancel: &cancel,
            effects: Vec::new(),
        };
        work.task(async {
            Completed::Queue {
                request: 17,
                result: Err("observed result".into()),
            }
        });
        assert!(
            matches!(tasks.join_next().await.unwrap().unwrap(), Completed::Queue { request: 17, result: Err(error) } if error == "observed result")
        );
    }
}
