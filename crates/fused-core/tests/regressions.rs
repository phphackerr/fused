use fused_core::{Application, Element, Ui};
use fused_reactive::Signal;

#[test]
fn outer_branch_retires_nested_watchers_before_their_conditions_run() {
    let visible = Signal::new(true);
    let value = Signal::new(Some(7));
    let (outer, inner) = (visible.clone(), value.clone());
    let root = Element::when(
        move || outer.get(),
        move || {
            let inner = inner.clone();
            Element::when(
                move || inner.get().unwrap() > 0,
                || Element::label("ok", 12., 0, (20., 20.)),
            )
        },
    );
    let mut ui = Ui::new(root, 0);
    ui.layout((400., 300.)).unwrap();
    fused_reactive::batch(|| {
        value.set(None);
        visible.set(false);
    });
    ui.prepare().unwrap();
    assert!(ui.root().children().is_empty());
}

#[test]
fn rapid_remount_keeps_observing() {
    let sel = Signal::new(Some(1));
    let test = sel.clone();
    let inner = sel.clone();
    let branch = Element::when(
        move || test.get().is_some(),
        move || {
            let v = inner.clone();
            Element::bound_text(move || v.get().unwrap().to_string(), 16., 0, (50., 20.))
        },
    );
    let mut ui = Ui::new(branch, 0);
    ui.layout((500., 400.)).unwrap();
    sel.set(None);
    sel.set(Some(2));
    ui.prepare().unwrap();
    sel.set(Some(3));
    assert_eq!(ui.root().children()[0].text().as_deref(), Some("3"));
}

#[test]
fn dynamic_layout_respects_declared_dimensions() {
    let visible = Signal::new(true);
    let source = visible.clone();
    let branch = Element::when(
        move || source.get(),
        || Element::label("value", 16., 0, (100., 20.)),
    );
    let mut ui = Ui::new(
        Element::column([branch], 8.).sized(Some(280.), Some(160.)),
        0,
    );
    for show in [true, false, true] {
        visible.set(show);
        ui.layout((500., 400.)).unwrap();
        let bounds = ui.root().bounds();
        assert_eq!((bounds.width, bounds.height), (280., 160.));
    }
}
