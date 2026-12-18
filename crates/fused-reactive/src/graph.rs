use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    rc::{Rc, Weak},
};

thread_local! {
    static ACTIVE: RefCell<Option<Rc<Observer>>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Weak<Observer>>> = const { RefCell::new(VecDeque::new()) };
    static FLUSHING: Cell<bool> = const { Cell::new(false) };
}

type Listeners = RefCell<BTreeMap<usize, Weak<Observer>>>;

#[derive(Clone, Default)]
pub(crate) struct Source(Rc<Listeners>);

impl Source {
    pub fn track(&self) {
        ACTIVE.with_borrow(|active| {
            if let Some(observer) = active {
                let key = Rc::as_ptr(observer) as usize;
                if self
                    .0
                    .borrow_mut()
                    .insert(key, Rc::downgrade(observer))
                    .is_none()
                {
                    observer.inputs.borrow_mut().push(Rc::downgrade(&self.0));
                }
            }
        });
    }

    // Mark the entire reachable graph before running effects. This prevents
    // a diamond dependency from exposing a mixture of old and new values.
    fn invalidate(&self) {
        for weak in self.0.borrow().values() {
            if let Some(observer) = weak.upgrade()
                && !observer.dirty.replace(true)
            {
                match &observer.kind {
                    Kind::Memo(output) => output.invalidate(),
                    Kind::Effect(_) => QUEUE.with_borrow_mut(|q| q.push_back(weak.clone())),
                }
            }
        }
    }

    pub fn notify(&self) {
        self.invalidate();
        if FLUSHING.replace(true) {
            return;
        }
        let _guard = FlushGuard;
        while let Some(weak) = QUEUE.with_borrow_mut(VecDeque::pop_front) {
            if let Some(observer) = weak.upgrade() {
                observer.run()
            }
        }
    }
}

struct FlushGuard;
impl Drop for FlushGuard {
    fn drop(&mut self) {
        FLUSHING.set(false)
    }
}

enum Kind {
    Memo(Source),
    Effect(Box<dyn Fn()>),
}

pub(crate) struct Observer {
    inputs: RefCell<Vec<Weak<Listeners>>>,
    dirty: Cell<bool>,
    running: Cell<bool>,
    kind: Kind,
}

struct Scope<'a> {
    previous: Option<Rc<Observer>>,
    current: &'a Observer,
}

impl Drop for Scope<'_> {
    fn drop(&mut self) {
        ACTIVE.replace(self.previous.take());
        self.current.running.set(false);
    }
}

impl Observer {
    fn new(kind: Kind) -> Rc<Self> {
        Rc::new(Self {
            kind,
            inputs: RefCell::default(),
            dirty: Cell::new(true),
            running: Cell::new(false),
        })
    }
    pub fn memo(output: Source) -> Rc<Self> {
        Self::new(Kind::Memo(output))
    }
    pub fn effect(f: impl Fn() + 'static) -> Rc<Self> {
        Self::new(Kind::Effect(Box::new(f)))
    }
    pub fn dirty(&self) -> bool {
        self.dirty.get()
    }
    pub fn disconnect(&self) {
        let key = std::ptr::from_ref(self) as usize;
        for input in self.inputs.borrow_mut().drain(..) {
            if let Some(source) = input.upgrade() {
                source.borrow_mut().remove(&key);
            }
        }
    }

    pub fn collect<R>(self: &Rc<Self>, compute: impl FnOnce() -> R) -> R {
        assert!(!self.running.replace(true), "cyclic reactive computation");
        self.disconnect();
        let _scope = Scope {
            previous: ACTIVE.replace(Some(self.clone())),
            current: self,
        };
        let result = compute();
        self.dirty.set(false);
        result
    }

    pub fn run(self: &Rc<Self>) {
        if let Kind::Effect(effect) = &self.kind {
            self.collect(effect)
        }
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        self.disconnect()
    }
}
