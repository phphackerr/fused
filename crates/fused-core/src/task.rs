//! Run work on background threads and deliver results on the UI thread.
//!
//! [`spawn`] spawns a plain OS thread and returns a [`Task`]. Call
//! [`Task::then`] on the UI thread to run a callback with the result at the
//! next frame. The reactive graph is single-threaded, so callbacks always
//! run on the UI thread: signals may be written from them safely.
use std::{
    any::Any,
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Mutex,
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
};

use winit::event_loop::EventLoopProxy;

thread_local! {
    // Pollers return true while the task is still running.
    static POLLERS: RefCell<Vec<Box<dyn FnMut() -> bool>>> = const { RefCell::new(Vec::new()) };
}

static PROXY: Mutex<Option<EventLoopProxy<()>>> = Mutex::new(None);

/// Called by the event loop before it starts.
pub(crate) fn set_proxy(proxy: EventLoopProxy<()>) {
    *PROXY.lock().unwrap() = Some(proxy);
}

fn wake() {
    if let Some(proxy) = PROXY.lock().unwrap().as_ref() {
        let _ = proxy.send_event(());
    }
}

/// Run callbacks for finished background work. Returns true when at least one
/// callback ran.
pub(crate) fn drain() -> bool {
    // Callbacks may start more work, so none may run while the list is borrowed.
    let mut pollers = POLLERS.take();
    let before = pollers.len();
    pollers.retain_mut(|poll| poll());
    let ran = pollers.len() != before;
    POLLERS.with_borrow_mut(|added| {
        pollers.append(added);
        *added = pollers;
    });
    ran
}

/// Background work started with [`spawn`]. Call [`Task::then`] on the UI
/// thread to receive its result. Dropping a task detaches it: the thread
/// keeps running and its result is discarded.
pub struct Task<R> {
    rx: Option<Receiver<Result<R, String>>>,
}

/// Run `work` on a background thread. Panics are caught and delivered as
/// `Err` to [`Task::then`] callbacks.
pub fn spawn<R>(work: impl FnOnce() -> R + Send + 'static) -> Task<R>
where
    R: Send + 'static,
{
    let (tx, rx) = channel();
    thread::spawn(move || {
        let _ = tx.send(catch_unwind(AssertUnwindSafe(work)).map_err(panic_message));
        wake();
    });
    Task { rx: Some(rx) }
}

fn panic_message(payload: Box<dyn Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "background task panicked".to_owned()
    }
}

impl<R: Send + 'static> Task<R> {
    /// Deliver the result on the UI thread at the next frame. Writes made by
    /// the callback reach subscribers together, as in an event handler. Must be called
    /// on the UI thread; the task is consumed and the callback runs at most
    /// once. Without a running event loop the callback still runs on the
    /// next drain, for example from `Ui::prepare`.
    pub fn then(mut self, callback: impl FnOnce(Result<R, String>) + 'static) {
        let Some(rx) = self.rx.take() else {
            return;
        };
        let mut callback = Some(callback);
        POLLERS.with_borrow_mut(|pollers| {
            pollers.push(Box::new(move || match rx.try_recv() {
                Ok(result) => {
                    if let Some(callback) = callback.take() {
                        fused_reactive::batch(|| callback(result));
                    }
                    false
                }
                Err(TryRecvError::Empty) => true,
                Err(TryRecvError::Disconnected) => false,
            }));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc::channel as std_channel,
        },
    };

    #[test]
    fn result_is_delivered_on_drain() {
        let (done_tx, done_rx) = std_channel();
        spawn(|| 40 + 2).then(move |result| {
            assert_eq!(result.unwrap(), 42);
            done_tx.send(()).unwrap();
        });
        for _ in 0..1000 {
            drain();
            if done_rx.try_recv().is_ok() {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("task result was not delivered");
    }

    #[test]
    fn panic_is_delivered_as_error() {
        let (done_tx, done_rx) = std_channel();
        spawn(|| -> usize { panic!("boom") }).then(move |result| {
            assert_eq!(result.unwrap_err(), "boom");
            done_tx.send(()).unwrap();
        });
        for _ in 0..1000 {
            drain();
            if done_rx.try_recv().is_ok() {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("task panic was not delivered");
    }

    #[test]
    fn callback_runs_once() {
        let runs = Rc::new(AtomicUsize::new(0));
        let counter = Rc::clone(&runs);
        spawn(|| ()).then(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        for _ in 0..1000 {
            drain();
            thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn callback_can_start_more_work() {
        let (done_tx, done_rx) = std_channel();
        spawn(|| 1).then(move |first| {
            spawn(move || first.unwrap() + 1).then(move |second| {
                done_tx.send(second.unwrap()).unwrap();
            });
        });
        for _ in 0..1000 {
            drain();
            if let Ok(value) = done_rx.try_recv() {
                assert_eq!(value, 2);
                return;
            }
            thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("nested task result was not delivered");
    }

    #[test]
    fn drain_reports_whether_callbacks_ran() {
        spawn(|| ()).then(|_| {});
        let mut delivered = false;
        for _ in 0..1000 {
            if drain() {
                delivered = true;
                break;
            }
            thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(delivered);
        assert!(!drain());
    }

    #[test]
    fn unused_task_result_is_discarded() {
        let (done_tx, done_rx) = channel::<()>();
        let task = spawn(|| 1);
        drop(task);
        drop(done_tx);
        // The detached thread may still be running; just ensure no panic.
        let _ = done_rx.try_recv();
    }

    #[test]
    fn work_runs_off_the_calling_thread() {
        let caller = thread::current().id();
        let (tx, rx) = channel();
        spawn(move || tx.send(thread::current().id()).unwrap()).then(|_| {});
        let worker = rx.recv().unwrap();
        assert_ne!(caller, worker);
    }

    #[test]
    fn arc_shared_state_is_sendable() {
        let counter = Arc::new(AtomicUsize::new(0));
        let worker = Arc::clone(&counter);
        let (done_tx, done_rx) = std_channel();
        spawn(move || {
            worker.fetch_add(1, Ordering::SeqCst);
        })
        .then(move |_| {
            done_tx.send(()).unwrap();
        });
        for _ in 0..1000 {
            drain();
            if done_rx.try_recv().is_ok() {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }
}
