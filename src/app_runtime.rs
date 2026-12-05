use std::ops::Deref;

pub(super) struct BackgroundRuntime(Option<tokio::runtime::Runtime>);

impl BackgroundRuntime {
    pub fn new() -> std::io::Result<Self> {
        tokio::runtime::Runtime::new().map(|runtime| Self(Some(runtime)))
    }
}

impl Deref for BackgroundRuntime {
    type Target = tokio::runtime::Runtime;
    fn deref(&self) -> &Self::Target {
        self.0
            .as_ref()
            .expect("App runtime is available until shutdown")
    }
}

impl Drop for BackgroundRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            // A blocked filesystem must not retain the GUI or its workspace ownership.
            runtime.shutdown_timeout(std::time::Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    #[test]
    fn a_stalled_file_worker_cannot_hold_application_shutdown() {
        let runtime = BackgroundRuntime::new().unwrap();
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        runtime.spawn_blocking(move || {
            started_tx.send(()).unwrap();
            let _ = release_rx.recv();
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let begin = Instant::now();
        let shutdown = std::thread::spawn(move || {
            drop(runtime);
            done_tx.send(()).unwrap();
        });
        let bounded = done_rx.recv_timeout(Duration::from_millis(500)).is_ok();
        release_tx.send(()).unwrap();
        shutdown.join().unwrap();
        assert!(
            bounded,
            "Shutdown waited for the stalled worker: {:?}",
            begin.elapsed()
        );
    }
}
