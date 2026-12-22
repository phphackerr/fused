use fused_core::PointerEvent;
use fused_core::{Application, Canvas, Element, Key, KeyEvent, Ui, WindowError};
use std::{cell::RefCell, rc::Rc};

struct Probe(Rc<RefCell<Vec<(bool, Key)>>>);

impl Application for Probe {
    fn layout(&mut self, _: (f32, f32)) -> Result<(), WindowError> {
        Ok(())
    }

    fn draw(&mut self, _: &mut Canvas) {}

    fn pointer(&mut self, _: PointerEvent) -> bool {
        false
    }

    fn key(&mut self, event: KeyEvent) -> bool {
        self.0.borrow_mut().push((true, event.key));
        true
    }

    fn key_up(&mut self, event: KeyEvent) -> bool {
        self.0.borrow_mut().push((false, event.key));
        true
    }
}

#[test]
fn focused_widgets_receive_tab_and_key_release_with_control_tab_reserved_for_focus() {
    let left = Rc::new(RefCell::new(Vec::new()));
    let right = Rc::new(RefCell::new(Vec::new()));
    let a = Element::widget(Probe(left.clone()), (100., 60.));
    let b = Element::widget(Probe(right.clone()), (100., 60.));
    let (a_id, b_id) = (a.id(), b.id());
    let mut ui = Ui::new(Element::row([a, b], 0.), 0);
    ui.layout((300., 120.)).unwrap();
    ui.set_focus(Some(a_id));

    assert!(ui.key(KeyEvent::new(Key::Tab)));
    assert!(ui.key(KeyEvent::new(Key::Function(5))));
    assert!(ui.key_up(KeyEvent::new(Key::Function(5))));
    let mut cycle = KeyEvent::new(Key::Tab);
    cycle.modifiers.control = true;
    assert!(ui.key(cycle));
    assert_eq!(ui.focused(), Some(b_id));
    assert!(ui.key(KeyEvent::new(Key::Escape)));

    assert_eq!(
        *left.borrow(),
        [
            (true, Key::Tab),
            (true, Key::Function(5)),
            (false, Key::Function(5))
        ]
    );
    assert_eq!(*right.borrow(), [(true, Key::Escape)]);
}
