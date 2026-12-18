//! Single-threaded reactive values for the UI thread.
//!
//! Reads in a memo or subscription register dependencies automatically.
//! Keep memo computations pure. Use event handlers to write signals.
mod graph;

use graph::{Observer, Source};
use std::{cell::RefCell, rc::Rc};

/// A shared mutable value. Clones share both state and subscribers.
pub struct Signal<T> {
    value: Rc<RefCell<T>>,
    source: Source,
}

impl<T> Clone for Signal<T> {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            source: self.source.clone(),
        }
    }
}

impl<T> Signal<T> {
    pub fn new(value: T) -> Self {
        Self {
            value: Rc::new(RefCell::new(value)),
            source: Source::default(),
        }
    }
    pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        self.source.track();
        read(&self.value.borrow())
    }
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }
    /// Notify only when the value changes.
    pub fn set(&self, value: T)
    where
        T: PartialEq,
    {
        if *self.value.borrow() != value {
            self.update(|slot| *slot = value);
        }
    }
    /// Mutate in place and unconditionally notify after the borrow ends.
    pub fn update(&self, write: impl FnOnce(&mut T)) {
        write(&mut self.value.borrow_mut());
        self.source.notify();
    }
}

struct Computation<T> {
    compute: Box<dyn Fn() -> T>,
    cache: RefCell<Option<T>>,
    observer: Rc<Observer>,
    output: Source,
}

/// Runs `f` and delivers every resulting notification in a single flush, so
/// observers never see a mixture of values from before and after the batch.
pub fn batch<R>(f: impl FnOnce() -> R) -> R {
    struct Batch;
    impl Drop for Batch {
        fn drop(&mut self) {
            graph::BATCH_DEPTH.with(|d| d.set(d.get() - 1));
            // Never run user callbacks during unwinding.
            if !std::thread::panicking() {
                graph::flush()
            }
        }
    }
    graph::BATCH_DEPTH.with(|d| d.set(d.get() + 1));
    let _batch = Batch;
    f()
}

/// Lazily recomputes once after any number of dependency changes.
pub struct Memo<T>(Rc<Computation<T>>);

impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Memo<T> {
    pub fn new(compute: impl Fn() -> T + 'static) -> Self {
        let output = Source::default();
        Self(Rc::new(Computation {
            compute: Box::new(compute),
            cache: RefCell::new(None),
            observer: Observer::memo(output.clone()),
            output,
        }))
    }

    pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        let c = &self.0;
        c.output.track();
        if c.observer.dirty() {
            let value = c.observer.collect(&c.compute);
            c.cache.replace(Some(value));
        }
        read(
            c.cache
                .borrow()
                .as_ref()
                .expect("memo initialized on first read"),
        )
    }

    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }
}

/// Runs immediately and again after a dependency changes. Dropping the
/// handle disconnects all dependencies, including queued notifications.
#[must_use = "keep the subscription alive for as long as the binding is mounted"]
pub struct Subscription(Rc<Observer>);

/// A non-owning handle used to disconnect a subscription early.
#[derive(Clone)]
pub struct SubscriptionWeak(std::rc::Weak<Observer>);

impl SubscriptionWeak {
    /// Disconnect the subscription if it is still alive.
    pub fn kill(&self) {
        if let Some(observer) = self.0.upgrade() {
            observer.kill();
        }
    }
}

impl Subscription {
    pub fn new(effect: impl Fn() + 'static) -> Self {
        let observer = Observer::effect(effect);
        observer.run();
        Self(observer)
    }

    /// Like [`Subscription::new`], but runs before ordinary effects in the
    /// same flush. Used for tree structure that must retire stale bindings
    /// before they can observe an inconsistent snapshot.
    pub fn structural(effect: impl Fn() + 'static) -> Self {
        let observer = Observer::structural(effect);
        observer.run();
        Self(observer)
    }

    pub fn downgrade(&self) -> SubscriptionWeak {
        SubscriptionWeak(Rc::downgrade(&self.0))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.0.disconnect()
    }
}
