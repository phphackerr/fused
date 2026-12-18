use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    rc::{Rc, Weak},
};

thread_local! {
    static ACTIVE: RefCell<Option<Rc<Observer>>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Weak<Observer>>> = const { RefCell::new(VecDeque::new()) };
    // Structural watchers run before ordinary effects so a removed branch
    // can unsubscribe its children before they observe a stale snapshot.
    // Parents are mounted before children. Allocation addresses and the order
    // in which a batch writes signals cannot determine this ordering.
    static NEXT_ORDER: Cell<u64> = const { Cell::new(0) };
    static PRIORITY: RefCell<BTreeMap<u64,Weak<Observer>>> = const { RefCell::new(BTreeMap::new()) };
    static FLUSHING: Cell<bool> = const { Cell::new(false) };
    pub(crate) static BATCH_DEPTH: Cell<u32> = const { Cell::new(0) };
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
                && !observer.dead.get()
                && !observer.dirty.replace(true)
            {
                match &observer.kind {
                    Kind::Memo(output) => output.invalidate(),
                    Kind::Effect {
                        order: Some(order), ..
                    } => PRIORITY.with_borrow_mut(|q| {
                        q.insert(*order, weak.clone());
                    }),
                    Kind::Effect { order: None, .. } => {
                        QUEUE.with_borrow_mut(|q| q.push_back(weak.clone()))
                    }
                }
            }
        }
    }

    pub fn notify(&self) {
        self.invalidate();
        flush();
    }
}

pub(crate) fn flush() {
    if BATCH_DEPTH.with(Cell::get) > 0 || FLUSHING.replace(true) {
        return;
    }
    let _guard = FlushGuard;
    loop {
        let next = PRIORITY
            .with_borrow_mut(|q| q.pop_first().map(|(_, observer)| observer))
            .or_else(|| QUEUE.with_borrow_mut(VecDeque::pop_front));
        let Some(weak) = next else { break };
        if let Some(observer) = weak.upgrade() {
            observer.run()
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
    Effect {
        order: Option<u64>,
        f: Box<dyn Fn()>,
    },
}

pub(crate) struct Observer {
    inputs: RefCell<Vec<Weak<Listeners>>>,
    dirty: Cell<bool>,
    running: Cell<bool>,
    dead: Cell<bool>,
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
            dead: Cell::new(false),
        })
    }
    pub fn memo(output: Source) -> Rc<Self> {
        Self::new(Kind::Memo(output))
    }
    pub fn effect(f: impl Fn() + 'static) -> Rc<Self> {
        Self::new(Kind::Effect {
            order: None,
            f: Box::new(f),
        })
    }
    /// Effects that mutate tree structure. They run before ordinary effects
    /// in the same flush so removed subtrees stop observing signals first.
    pub fn structural(f: impl Fn() + 'static) -> Rc<Self> {
        Self::new(Kind::Effect {
            order: Some(NEXT_ORDER.with(|next| next.replace(next.get() + 1))),
            f: Box::new(f),
        })
    }
    pub fn dirty(&self) -> bool {
        self.dirty.get()
    }
    /// Permanently disconnect this observer; queued runs become no-ops.
    pub fn kill(&self) {
        self.dead.set(true);
        self.disconnect();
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
        if self.dead.get() {
            return;
        }
        if let Kind::Effect { f, .. } = &self.kind {
            self.collect(f)
        }
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        self.disconnect()
    }
}
