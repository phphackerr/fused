use fused_reactive::{Memo, Signal, Subscription};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[test]
fn memo_is_lazy_and_replaces_dependencies() {
    let left = Signal::new(true);
    let a = Signal::new(1);
    let b = Signal::new(2);
    let runs = Rc::new(Cell::new(0));
    let selected = Memo::new({
        let (left, a, b, runs) = (left.clone(), a.clone(), b.clone(), runs.clone());
        move || {
            runs.set(runs.get() + 1);
            if left.get() { a.get() } else { b.get() }
        }
    });
    assert_eq!(runs.get(), 0);
    assert_eq!(selected.get(), 1);
    a.set(3);
    a.set(4);
    assert_eq!(selected.get(), 4);
    left.set(false);
    assert_eq!(selected.get(), 2);
    a.set(9);
    assert_eq!(selected.get(), 2);
    assert_eq!(runs.get(), 3);
}

#[test]
fn diamond_publishes_one_consistent_snapshot_and_unsubscribes() {
    let value = Signal::new(2_i32);
    let a = value.clone();
    let b = value.clone();
    let doubled = Memo::new(move || a.get() * 2);
    let squared = Memo::new(move || b.get().pow(2u32));
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let sub = Subscription::new(move || sink.borrow_mut().push((doubled.get(), squared.get())));
    value.set(2_i32);
    value.update(|v| *v += 1);
    drop(sub);
    value.set(4);
    assert_eq!(*log.borrow(), [(4, 4), (6, 9)]);
}

#[test]
fn batch_delivers_one_consistent_snapshot() {
    let a = Signal::new(0);
    let b = Signal::new(0);
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let (ra, rb) = (a.clone(), b.clone());
    let _sub = Subscription::new(move || sink.borrow_mut().push((ra.get(), rb.get())));
    fused_reactive::batch(|| {
        a.set(1);
        b.set(2);
    });
    assert_eq!(*log.borrow(), [(0, 0), (1, 2)]);
}

#[test]
fn nested_writes_are_delivered_after_the_current_callback() {
    let a = Signal::new(0);
    let b = Signal::new(0);
    let out = Rc::new(Cell::new(0));
    let sink = out.clone();
    let reader = b.clone();
    let _reader = Subscription::new(move || sink.set(reader.get()));
    let input = a.clone();
    let _writer = Subscription::new(move || b.set(input.get() + 1));
    a.set(10);
    assert_eq!(out.get(), 11);
}

#[test]
fn batch_depth_recovers_after_unwind() {
    let n = Signal::new(0);
    let value = n.clone();
    let seen = Rc::new(Cell::new(0));
    let sink = seen.clone();
    let _sub = Subscription::new(move || sink.set(value.get()));
    let _ = std::panic::catch_unwind(|| fused_reactive::batch(|| panic!("interrupted handler")));
    n.set(42);
    assert_eq!(seen.get(), 42);
}

#[test]
fn guards_read_a_snapshot_and_never_block_writes() {
    let items = Signal::new(vec![1, 2]);
    assert_eq!(items.guard().len() + items.guard().len(), 4);
    for item in items.guard().iter() {
        items.update(|items| items.push(item * 10));
    }
    assert_eq!(items.get(), [1, 2, 10, 20]);
}

#[test]
fn mutated_guard_notifies_once_outside_a_batch() {
    let items = Signal::new(vec![1]);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let _watch = Subscription::new({
        let (items, seen) = (items.clone(), seen.clone());
        move || seen.borrow_mut().push(items.get())
    });
    items.guard().push(2);
    let _ = items.guard().len();
    assert_eq!(*seen.borrow(), [vec![1], vec![1, 2]]);
}

#[test]
#[should_panic(expected = "split the expression")]
fn overlapping_guard_writes_are_not_lost_silently() {
    let items = Signal::new(vec![1]);
    let mut guard = items.guard();
    guard.push(2);
    items.update(|items| items.push(3));
}
