use eframe::egui::Ui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

/// Tells work on another thread whether its result is still wanted.
pub struct Wanted(Arc<AtomicBool>);

impl Wanted {
    pub fn still(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Something worked out on a thread of its own. Dropping it stops the work.
pub struct Background<T> {
    arriving: Option<Receiver<T>>,
    wanted: Arc<AtomicBool>,
}

impl<T: Send + 'static> Background<T> {
    const LOOK_AGAIN_AFTER: Duration = Duration::from_millis(50);

    pub fn start(work: impl FnOnce(Wanted) -> Option<T> + Send + 'static) -> Self {
        let wanted = Arc::new(AtomicBool::new(true));
        let told = Wanted(Arc::clone(&wanted));
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            if let Some(result) = work(told) {
                let _ = sender.send(result);
            }
        });
        Self {
            arriving: Some(receiver),
            wanted,
        }
    }

    pub fn is_running(&self) -> bool {
        self.arriving.is_some()
    }

    /// The result, once, when it has arrived; until then the window looks again soon.
    pub fn arrived(&mut self, ui: &Ui) -> Option<T> {
        match self.arriving.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => {
                ui.ctx().request_repaint_after(Self::LOOK_AGAIN_AFTER);
                None
            }
            finished => {
                self.arriving = None;
                finished.ok()
            }
        }
    }
}

impl<T> Drop for Background<T> {
    fn drop(&mut self) {
        self.wanted.store(false, Ordering::Relaxed);
    }
}
