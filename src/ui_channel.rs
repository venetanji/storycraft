use eframe::egui;
use std::sync::mpsc;

pub struct Sender<T> {
    inner: mpsc::Sender<T>,
    ctx: egui::Context,
}
impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            ctx: self.ctx.clone(),
        }
    }
}
impl<T> Sender<T> {
    pub fn send(&self, value: T) -> Result<(), mpsc::SendError<T>> {
        let result = self.inner.send(value);
        self.ctx.request_repaint();
        result
    }
}
pub fn channel<T>(ctx: &egui::Context) -> (Sender<T>, mpsc::Receiver<T>) {
    let (inner, receiver) = mpsc::channel();
    (
        Sender {
            inner,
            ctx: ctx.clone(),
        },
        receiver,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    #[test]
    fn background_result_wakes_the_native_ui_and_delivers_the_same_event() {
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run(Default::default(), |_| {});
        }
        let wakes = Arc::new(AtomicUsize::new(0));
        let seen = wakes.clone();
        ctx.set_request_repaint_callback(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        let (tx, rx) = channel(&ctx);
        std::thread::spawn(move || tx.send("generation completed").unwrap())
            .join()
            .unwrap();
        assert_eq!(rx.try_recv().unwrap(), "generation completed");
        assert!(
            wakes.load(Ordering::SeqCst) > 0,
            "a channel message must wake the UI without mouse input"
        );
    }
}
