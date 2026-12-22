use fused_core::{Application, Element, TextRendering, TextSmoothing, Ui};
use fused_reactive::Signal;
use std::{cell::Cell, rc::Rc};

#[test]
fn text_options_apply_to_an_open_window() {
    let options = Signal::new(TextRendering::default());
    let mut ui = Ui::new(Element::column([], 0.), 0).with_text_rendering(options.clone());
    let redraws = Rc::new(Cell::new(0));
    ui.on_redraw_ready(Rc::new({
        let redraws = redraws.clone();
        move || redraws.set(redraws.get() + 1)
    }));
    assert_eq!(ui.text_rendering(), TextRendering::default());
    let before = redraws.get();
    let gray = TextRendering {
        smoothing: TextSmoothing::Gray,
        density: 1.3,
        ..Default::default()
    };
    options.set(gray);
    assert_eq!(redraws.get(), before + 1);
    assert_eq!(ui.text_rendering(), gray);
}
