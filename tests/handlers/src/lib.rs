//! Runs compiled handlers, because generated code that merely parses can still
//! fail to build, panic, or lose a write.
#![cfg(test)]
include!(concat!(env!("OUT_DIR"), "/fused.rs"));

use fused::prelude::{Application, Element, Key, KeyEvent, PointerEvent, Ui};
use std::time::{Duration, Instant};

fn select(element: &Element, test: fn(&Element) -> bool) -> Option<&Element> {
    if test(element) {
        return Some(element);
    }
    element.children().iter().find_map(|c| select(c, test))
}

struct Point {
    count: usize,
}

fn find<'a>(element: &'a Element, text: &str) -> Option<&'a Element> {
    if element.text().as_deref() == Some(text) {
        return Some(element);
    }
    element.children().iter().find_map(|c| find(c, text))
}

fn click(ui: &mut Ui, label: &str) {
    let bounds = find(ui.root(), label).expect("button exists").bounds();
    ui.pointer(PointerEvent::Move(
        bounds.x + bounds.width / 2.,
        bounds.y + bounds.height / 2.,
    ));
    ui.pointer(PointerEvent::Press);
    ui.pointer(PointerEvent::Release);
}

/// Background results arrive on a later frame.
fn wait_for(ui: &mut Ui, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        ui.prepare().unwrap();
        if find(ui.root(), text).is_some() {
            return;
        }
        if Instant::now() > deadline {
            let shown: Vec<_> = ui.root().children().iter().map(Element::text).collect();
            panic!("expected {text:?}, shown {shown:?}");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Click a button on a fresh app and compare the rendered state.
fn check(button: &str, expected: &str) {
    let mut ui = app();
    ui.layout((800., 2000.)).unwrap();
    click(&mut ui, button);
    wait_for(&mut ui, expected);
}

#[test]
fn init_can_write_from_a_background_result() {
    let mut ui = app();
    ui.layout((800., 2000.)).unwrap();
    wait_for(&mut ui, "started 1");
}

#[test]
fn repeated_reads() {
    check("repeated_reads", "[1, 2] 4 \" n \" (1, \"t\") None");
}

#[test]
fn push_in_match() {
    check("push_in_match", "[1, 2, 5] 0 \" n \" (1, \"t\") None");
}

#[test]
fn read_in_loop() {
    check("read_in_loop", "[1, 2] 1 \" n \" (1, \"t\") None");
}

#[test]
fn push_in_loop() {
    check("push_in_loop", "[1, 2, 10, 20] 0 \" n \" (1, \"t\") None");
}

#[test]
fn drain_queue() {
    check("drain_queue", "[] 8 \" n \" (1, \"t\") None");
}

#[test]
fn retain() {
    check("retain", "[2] 0 \" n \" (1, \"t\") None");
}

#[test]
fn sort_desc() {
    check("sort_desc", "[2, 1] 0 \" n \" (1, \"t\") None");
}

#[test]
fn write_index() {
    check("write_index", "[9, 3] 0 \" n \" (1, \"t\") None");
}

#[test]
fn write_field() {
    check("write_field", "[1, 2] 0 \" n \" (4, \"tn!\") None");
}

#[test]
fn mutable_borrow() {
    check("mutable_borrow", "[1, 2] 0 \" n \" (1, \"t\") None");
}

#[test]
fn iter_mut() {
    check("iter_mut", "[2, 3] 0 \" n \" (1, \"t\") None");
}

#[test]
fn consume() {
    check("consume", "[1, 2] 3 \"t\" (1, \"t\") Some(1)");
}

#[test]
fn scopes() {
    check("scopes", "[1, 2] 1 \"1\" (1, \"t\") None");
}

#[test]
fn macros() {
    check("macros", "[1, 1] 8 \"2|   0|1|{count}\" (1, \"t\") None");
}

#[test]
fn shorthand() {
    check("shorthand", "[1, 2] 2 \" n \" (1, \"t\") None");
}

#[test]
fn borrowed_compound() {
    check("borrowed_compound", "[1, 2] 0 \" n nt\" (1, \"t\") None");
}

#[test]
fn load() {
    check("load", "[1, 2, 4] 4 \" n \" (1, \"t\") None");
}

#[test]
fn load_nested() {
    check("load_nested", "[1, 2] 2 \" n \" (1, \"t\") None");
}

#[test]
fn chain() {
    check("chain", "[1, 2, 5] 4 \" n \" (1, \"t\") None");
}

#[test]
fn controls() {
    fn boxes(ui: &Ui) -> Vec<&Element> {
        fn visit<'a>(element: &'a Element, out: &mut Vec<&'a Element>) {
            out.extend(element.checked().is_some().then_some(element));
            element.children().iter().for_each(|c| visit(c, out));
        }
        let mut found = vec![];
        visit(ui.root(), &mut found);
        found
    }
    fn toggle(ui: &mut Ui, index: usize) {
        let bounds = boxes(ui)[index].bounds();
        ui.pointer(PointerEvent::Move(bounds.x + 2., bounds.y + 2.));
        ui.pointer(PointerEvent::Press);
        ui.pointer(PointerEvent::Release);
        ui.prepare().unwrap();
    }
    let mut ui = app();
    ui.layout((800., 2000.)).unwrap();
    toggle(&mut ui, 1);
    assert_eq!(boxes(&ui)[1].checked(), Some(false), "disabled at first");
    click(&mut ui, "agree 0");
    wait_for(&mut ui, "[1, 2] 0 \"true true\" (1, \"t\") None");
    toggle(&mut ui, 1);
    assert_eq!(boxes(&ui)[1].checked(), Some(true));
    // Already counted once, so the button is disabled.
    click(&mut ui, "once");
    wait_for(&mut ui, "[1, 2] 1 \"true true\" (1, \"t\") None");
}

#[test]
fn compiled_overlay_positions_a_caret_without_moving_flow_content() {
    let mut ui = app();
    ui.layout((900., 1200.)).unwrap();
    let panel = ui.root().children().last().unwrap().bounds();
    let caret = find(ui.root(), "Caret").unwrap().bounds();
    let flow = find(ui.root(), "Flow").unwrap().bounds();
    assert_eq!((caret.x - panel.x, caret.y - panel.y), (80., 5.));
    assert_eq!((caret.width, caret.height), (2., 20.));
    assert_eq!((flow.x - panel.x, flow.y - panel.y), (60., 10.));
}

#[test]
fn reactive_caret_moves_without_recreating_the_node_or_moving_siblings() {
    let mut ui = app();
    ui.layout((900., 1200.)).unwrap();
    let before = find(ui.root(), "Caret").unwrap();
    let (id, old_bounds) = (before.id(), before.bounds());
    let flow = find(ui.root(), "Flow").unwrap().bounds();
    click(&mut ui, "Move caret");
    ui.prepare().unwrap();
    let after = find(ui.root(), "Caret").unwrap();
    assert_eq!(after.id(), id);
    assert_eq!(after.bounds().x, old_bounds.x + 24.);
    assert_eq!(after.bounds().y, old_bounds.y);
    assert_eq!(find(ui.root(), "Flow").unwrap().bounds(), flow);
}

#[test]
fn compiled_editor_row_updates_token_color_and_selection_width() {
    let mut ui = app();
    ui.layout((900., 1200.)).unwrap();
    let token = find(ui.root(), "let ").unwrap();
    let token_id = token.id();
    let token_bounds = token.bounds();
    let selection = find(ui.root(), "Selection").unwrap();
    let selection_id = selection.id();
    assert_eq!(selection.bounds().width, 24.);
    assert_eq!(token.reactive_colors(), [Some(0xb38be1), None]);

    click(&mut ui, "Move caret");
    ui.prepare().unwrap();

    let token = find(ui.root(), "let ").unwrap();
    let selection = find(ui.root(), "Selection").unwrap();
    assert_eq!(token.id(), token_id);
    assert_eq!(token.bounds(), token_bounds);
    assert_eq!(token.reactive_colors(), [Some(0x83c5e6), None]);
    assert_eq!(selection.id(), selection_id);
    assert_eq!(selection.bounds().width, 56.);
    assert_eq!(selection.reactive_colors(), [None, Some(0x527099)]);
}

#[test]
fn sliders_lists_and_button_text_follow_state() {
    let mut ui = app();
    ui.layout((800., 2000.)).unwrap();
    click(&mut ui, "ticked 0");
    wait_for(&mut ui, "ticked 1");

    let slider = select(ui.root(), |e| e.value().is_some()).unwrap().id();
    ui.set_focus(Some(slider));
    ui.key(KeyEvent::new(Key::Right));
    wait_for(&mut ui, "[1, 2] 1 \"level 1 1\" (1, \"t\") None");
    ui.key(KeyEvent::new(Key::End));
    wait_for(&mut ui, "[1, 2] 1 \"level 2 2\" (1, \"t\") None");

    click(&mut ui, "small");
    assert!(ui.open_list().is_some());
    ui.key(KeyEvent::new(Key::Down));
    ui.key(KeyEvent::new(Key::Enter));
    assert!(ui.open_list().is_none());
    wait_for(&mut ui, "[1, 2] 1 \"size large\" (1, \"t\") None");
    assert!(find(ui.root(), "large").is_some());
}
