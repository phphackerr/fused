use fused_core::{Application, Element, Ui};
use fused_reactive::Signal;
use std::{cell::Cell, rc::Rc};

#[test]
fn retained_rows_refresh_props_and_release_subscriptions_on_removal() {
    let rows = Signal::new(vec![(1, "one"), (2, "two")]);
    let source = rows.clone();
    let mounted = Rc::new(Cell::new(0));
    let cleaned = Rc::new(Cell::new(0));
    let reads = Rc::new(Cell::new(0));
    let tick = Signal::new(0);
    let build = {
        let (mounted, cleaned, reads, tick) = (
            mounted.clone(),
            cleaned.clone(),
            reads.clone(),
            tick.clone(),
        );
        move |row: Signal<(u32, &'static str)>| {
            let (mounted, cleaned, reads, tick) = (
                mounted.clone(),
                cleaned.clone(),
                reads.clone(),
                tick.clone(),
            );
            Element::bound_text(
                move || {
                    reads.set(reads.get() + 1);
                    format!("{}-{}", row.get().1, tick.get())
                },
                16.,
                0,
                (100., 20.),
            )
            .on_mount(move || {
                mounted.set(mounted.get() + 1);
                Box::new(move || cleaned.set(cleaned.get() + 1))
            })
        }
    };
    let mut ui = Ui::new(
        Element::keyed(move || source.get(), |row| row.0, build, 8.),
        0,
    );
    ui.layout((500., 400.)).unwrap();
    let id = ui.root().children()[0].id();
    rows.set(vec![(2, "two"), (1, "changed")]);
    ui.prepare().unwrap();
    let moved = &ui.root().children()[1];
    assert_eq!(moved.id(), id);
    assert_eq!(moved.text().as_deref(), Some("changed-0"));
    assert_eq!(mounted.get(), 2);
    assert_eq!(cleaned.get(), 0);
    rows.set(vec![(1, "changed")]);
    ui.prepare().unwrap();
    assert_eq!(cleaned.get(), 1);
    let before = reads.get();
    tick.set(1);
    assert_eq!(reads.get(), before + 1);
    drop(ui);
    assert_eq!(cleaned.get(), 2);
    tick.set(2);
    assert_eq!(reads.get(), before + 1);
}

#[test]
fn duplicate_keys_are_ignored_and_previous_rows_survive() {
    let rows = Signal::new(vec![1, 2]);
    let source = rows.clone();
    let mut ui = Ui::new(
        Element::keyed(
            move || source.get(),
            |n| *n,
            |n| Element::label(n.get().to_string(), 16., 0, (50., 20.)),
            4.,
        ),
        0,
    );
    ui.layout((200., 200.)).unwrap();
    let id = ui.root().children()[0].id();
    rows.set(vec![1, 1]);
    ui.prepare().unwrap();
    assert_eq!(ui.root().children()[0].id(), id);
    assert_eq!(ui.root().children().len(), 2);
    rows.set(vec![2, 1]);
    ui.prepare().unwrap();
    assert_eq!(ui.root().children()[1].id(), id);
}

#[test]
fn removed_branch_stops_observing_signals_before_unmount() {
    let sel = Signal::new(Some(1));
    let test = sel.clone();
    let inner_src = sel.clone();
    let mut ui = Ui::new(
        Element::when(
            move || test.get().is_some(),
            move || {
                let inner = inner_src.clone();
                Element::bound_text(move || inner.get().unwrap().to_string(), 16., 0, (50., 20.))
            },
        ),
        0,
    );
    ui.layout((200., 200.)).unwrap();
    // The branch still exists until the next prepare, but its text binding
    // must already be retired so `unwrap` never sees `None`.
    sel.set(None);
    ui.prepare().unwrap();
    assert!(ui.root().children().is_empty());
    sel.set(Some(2));
    ui.prepare().unwrap();
    assert_eq!(ui.root().children()[0].text().as_deref(), Some("2"));
}

#[test]
fn either_swaps_branches_and_retires_the_hidden_one() {
    let sel = Signal::new(Some(1));
    let test = sel.clone();
    let inner = sel.clone();
    let mut ui = Ui::new(
        Element::either(
            move || test.get().is_some(),
            move || {
                let inner = inner.clone();
                Element::bound_text(move || inner.get().unwrap().to_string(), 16., 0, (50., 20.))
            },
            || Element::label("none", 16., 0, (50., 20.)),
        ),
        0,
    );
    ui.layout((200., 200.)).unwrap();
    assert_eq!(ui.root().children()[0].text().as_deref(), Some("1"));
    // Flipping retires the yes-branch scope before unmount, so the stale
    // text binding never evaluates `unwrap` on `None`.
    sel.set(None);
    ui.prepare().unwrap();
    assert_eq!(ui.root().children()[0].text().as_deref(), Some("none"));
    sel.set(Some(2));
    ui.prepare().unwrap();
    assert_eq!(ui.root().children()[0].text().as_deref(), Some("2"));
}

#[test]
fn empty_branch_does_not_add_a_gap() {
    let visible = Signal::new(false);
    let source = visible.clone();
    let label = || Element::label("text", 16., 0, (100., 20.));
    let mut ui = Ui::new(
        Element::column(
            [label(), Element::when(move || source.get(), label), label()],
            8.,
        ),
        0,
    );
    ui.layout((200., 200.)).unwrap();
    assert_eq!(ui.root().bounds().height, 48.);
    visible.set(true);
    ui.prepare().unwrap();
    assert_eq!(ui.root().bounds().height, 76.);
    visible.set(false);
    ui.prepare().unwrap();
    assert_eq!(ui.root().bounds().height, 48.);
}
