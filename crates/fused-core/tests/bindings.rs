use fused_core::{Application, Element, Ui};
use fused_reactive::Signal;
use std::{cell::Cell, rc::Rc};

#[test]
fn independent_bindings_do_not_rerun_and_drop_with_the_tree() {
    let a = Signal::new(0);
    let b = Signal::new(0);
    let runs = Rc::new(Cell::new(0));
    let redraws = Rc::new(Cell::new(0));
    let left = Element::bound_text(
        {
            let a = a.clone();
            let runs = runs.clone();
            move || {
                runs.set(runs.get() + 1);
                (a.get() % 2).to_string()
            }
        },
        16.,
        0,
        (50., 20.),
    );
    let right = Element::bound_text(
        {
            let b = b.clone();
            move || b.get().to_string()
        },
        16.,
        0,
        (50., 20.),
    );
    let mut ui = Ui::new(Element::column([left, right], 8.), 0xffffff);
    let sink = redraws.clone();
    ui.on_redraw_ready(Rc::new(move || sink.set(sink.get() + 1)));
    b.set(1);
    assert_eq!(runs.get(), 1);
    assert_eq!(redraws.get(), 1);
    a.set(2);
    assert_eq!(redraws.get(), 1, "same text keeps its cache");
    a.set(3);
    assert_eq!(redraws.get(), 2);
    assert_eq!(runs.get(), 3);
    drop(ui);
    a.set(4);
    assert_eq!(runs.get(), 3);
    assert_eq!(Rc::strong_count(&redraws), 1);
}
