//! Single-threaded reactive values for the UI thread.
//!
//! Reads in a memo or subscription register dependencies automatically.
//! Keep memo computations pure. Use event handlers to write signals.
mod graph;

use graph::{Observer, Source};
use std::{
    cell::RefCell,
    ops::{Deref, DerefMut},
    rc::Rc,
};

/// A shared mutable value. Clones share both state and subscribers.
pub struct Signal<T> {
    // Guards keep the inner `Rc` as a snapshot, so reading through one never
    // blocks a write.
    value: Rc<RefCell<Rc<T>>>,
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
            value: Rc::new(RefCell::new(Rc::new(value))),
            source: Source::default(),
        }
    }
    fn snapshot(&self) -> Rc<T> {
        self.value.borrow().clone()
    }
    fn replace(&self, value: T) {
        let old = self.value.replace(Rc::new(value));
        // Drop the old value after the borrow ends: its destructor may read
        // this signal.
        drop(old);
        self.source.notify();
    }
    pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        self.source.track();
        read(&self.snapshot())
    }
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(Clone::clone)
    }
    /// A number that clones share and other live signals do not have.
    pub fn key(&self) -> usize {
        Rc::as_ptr(&self.value).addr()
    }
    /// Notify only when the value changes.
    pub fn set(&self, value: T)
    where
        T: PartialEq,
    {
        if *self.snapshot() != value {
            self.replace(value);
        }
    }
    /// Mutate in place, notify after the borrow ends, and return the result.
    /// The value is cloned only while a [`Guard`] still holds a snapshot.
    pub fn update<R>(&self, write: impl FnOnce(&mut T) -> R) -> R
    where
        T: Clone,
    {
        let result = write(Rc::make_mut(&mut self.value.borrow_mut()));
        self.source.notify();
        result
    }
    /// Call methods on the value, like `signal.guard().sort_by(compare)`.
    /// Reads see the value from when the guard was created. The first mutable
    /// access copies the value, and dropping the guard stores the copy and
    /// notifies subscribers.
    ///
    /// # Panics
    /// Dropping a guard panics if it was mutated and the signal was also
    /// written elsewhere in the meantime, because one write would be lost.
    pub fn guard(&self) -> Guard<'_, T> {
        Guard {
            signal: self,
            original: self.snapshot(),
            edited: None,
        }
    }
}

/// A short-lived view of a [`Signal`] value. See [`Signal::guard`].
pub struct Guard<'a, T> {
    signal: &'a Signal<T>,
    original: Rc<T>,
    edited: Option<T>,
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.edited.as_ref().unwrap_or(&self.original)
    }
}

impl<T: Clone> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.edited.get_or_insert_with(|| (*self.original).clone())
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        if let Some(value) = self.edited.take() {
            assert!(
                Rc::ptr_eq(&self.original, &self.signal.value.borrow()),
                "state was written while a mutable call on it was still in progress; \
                 split the expression into separate statements"
            );
            self.signal.replace(value);
        }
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
