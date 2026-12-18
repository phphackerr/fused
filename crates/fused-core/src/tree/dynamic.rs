use super::{Content, Element, Rc, RefCell, Subscription};
use fused_reactive::{Signal, SubscriptionWeak};
use std::collections::{BTreeMap, BTreeSet};

type Refresh = Box<dyn FnMut(&mut Vec<Element>) -> Result<bool, super::WindowError>>;
type Wake = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

pub(super) struct Dynamic {
    pub refresh: Refresh,
    pub wake: Wake,
    watch: Subscription,
    scopes: Scopes,
}

pub(super) struct Cleanup(pub Box<dyn FnMut()>);
impl Drop for Cleanup {
    fn drop(&mut self) {
        (self.0)()
    }
}

type Scopes = Rc<RefCell<Vec<Rc<RowScope>>>>;

/// The element tree owns the scopes. A parent can retire a nested list
/// without retaining any of its old rows or borrowing the live UI.
#[derive(Default)]
struct RowScope {
    retired: std::cell::Cell<bool>,
    subscriptions: Vec<SubscriptionWeak>,
    nested: Vec<Scopes>,
}

impl RowScope {
    fn collect(&mut self, node: &Element) {
        if let Some(dynamic) = &node.dynamic {
            self.subscriptions.push(dynamic.watch.downgrade());
            self.nested.push(dynamic.scopes.clone());
            return;
        }
        if let Content::Label {
            _subscription: Some(sub),
            ..
        } = &node.content
        {
            self.subscriptions.push(sub.downgrade());
        }
        for child in node.children() {
            self.collect(child);
        }
    }

    fn retire(&self) {
        if self.retired.replace(true) {
            return;
        }
        for sub in &self.subscriptions {
            sub.kill();
        }
        for group in &self.nested {
            for row in group.borrow().iter() {
                row.retire();
            }
        }
    }
}
impl Element {
    /// Runs once on first placement. The returned cleanup runs on removal.
    pub fn on_mount(mut self, mount: impl FnOnce() -> Box<dyn FnMut()> + 'static) -> Self {
        self.mount = Some(Box::new(move || Cleanup(mount())));
        self
    }

    /// Preserve each row's identity and local state across edits and reorders.
    /// Keys must be unique within a snapshot; duplicates are ignored. Only the
    /// latest pending snapshot is applied at the next layout or frame boundary.
    pub fn keyed<T: PartialEq + 'static, K: Ord + Clone + 'static>(
        read: impl Fn() -> Vec<T> + 'static,
        key: impl Fn(&T) -> K + 'static,
        build: impl Fn(Signal<T>) -> Element + 'static,
        gap: f32,
    ) -> Self {
        struct Row<T, K> {
            key: K,
            signal: Signal<T>,
            scope: Rc<RowScope>,
        }
        struct Shared<T, K> {
            rows: Vec<Row<T, K>>,
            // Items of surviving rows were already delivered to their signals.
            pending: Option<Vec<(K, Option<T>)>>,
            initial: bool,
        }
        let shared = Rc::new(RefCell::new(Shared::<T, K> {
            rows: Vec::new(),
            pending: None,
            initial: true,
        }));
        let wake: Wake = Rc::default();
        let scopes: Scopes = Default::default();
        let watch = Subscription::structural({
            let shared = shared.clone();
            let wake = wake.clone();
            move || {
                let snapshot: Vec<_> = read().into_iter().map(|item| (key(&item), item)).collect();
                let keys: BTreeSet<_> = snapshot.iter().map(|(k, _)| k).collect();
                if keys.len() != snapshot.len() {
                    eprintln!("Fused: ignored list update containing duplicate keys");
                    return;
                }
                let live: BTreeMap<_, _> = {
                    let shared = shared.borrow();
                    for row in &shared.rows {
                        if !keys.contains(&row.key) {
                            row.scope.retire();
                        }
                    }
                    shared
                        .rows
                        .iter()
                        .filter(|row| !row.scope.retired.get())
                        .map(|row| (row.key.clone(), row.signal.clone()))
                        .collect()
                };
                // Refresh surviving rows before ordinary effects run, so a
                // row never combines its old item with newer signal values.
                let pending = snapshot
                    .into_iter()
                    .map(|(key, item)| match live.get(&key) {
                        Some(signal) => {
                            signal.set(item);
                            (key, None)
                        }
                        None => (key, Some(item)),
                    })
                    .collect();
                shared.borrow_mut().pending = Some(pending);
                let request = wake.borrow().clone();
                if let Some(request) = request {
                    request()
                }
            }
        });
        let mut group = Self::column([], gap);
        let mounted = scopes.clone();
        group.dynamic = Some(Box::new(Dynamic {
            refresh: Box::new(move |children: &mut Vec<Element>| {
                fused_reactive::batch(|| {
                    let mut shared = shared.borrow_mut();
                    let Some(snapshot) = shared.pending.take() else {
                        return Ok(false);
                    };
                    let changed = std::mem::take(&mut shared.initial)
                        || shared.rows.iter().any(|r| r.scope.retired.get())
                        || !snapshot
                            .iter()
                            .map(|(k, _)| k)
                            .eq(shared.rows.iter().map(|r| &r.key));
                    if !changed {
                        return Ok(false);
                    }
                    let mut old: BTreeMap<_, _> = shared
                        .rows
                        .drain(..)
                        .zip(children.drain(..))
                        .filter(|(row, _)| !row.scope.retired.get())
                        .map(|(row, child)| (row.key.clone(), (row, child)))
                        .collect();
                    for (key, item) in snapshot {
                        let (row, child) = match old.remove(&key) {
                            Some(retained) => retained,
                            None => {
                                let item = item.expect("new rows carry their item");
                                let signal = Signal::new(item);
                                let child = build(signal.clone());
                                let mut scope = RowScope::default();
                                scope.collect(&child);
                                (
                                    Row {
                                        key,
                                        signal,
                                        scope: Rc::new(scope),
                                    },
                                    child,
                                )
                            }
                        };
                        shared.rows.push(row);
                        children.push(child);
                    }
                    mounted.replace(shared.rows.iter().map(|r| r.scope.clone()).collect());
                    Ok(true)
                })
            }),
            wake,
            watch,
            scopes,
        }));
        group
    }
    pub fn when(test: impl Fn() -> bool + 'static, build: impl Fn() -> Element + 'static) -> Self {
        Self::keyed(
            move || if test() { vec![()] } else { vec![] },
            |_| (),
            move |_| build(),
            0.,
        )
    }

    pub(super) fn reconcile(&mut self) -> Result<bool, super::WindowError> {
        let Content::Flex { children, .. } = &mut self.content else {
            return Ok(false);
        };
        let mut changed = false;
        if let Some(dynamic) = &mut self.dynamic {
            changed = (dynamic.refresh)(children)?;
        }
        for child in children.iter_mut() {
            changed |= child.reconcile()?
        }

        Ok(changed)
    }

    pub(super) fn hidden(&self) -> bool {
        self.dynamic.is_some() && self.children().is_empty()
    }
}
