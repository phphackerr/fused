//! Disabled controls, checkboxes and undo.
use fused_core::{
    Application, ButtonStyle, CheckboxStyle, Cursor, Element, ImeEvent, InputStyle, Key, KeyEvent,
    Modifiers, PointerEvent::*, Ui,
};
use fused_reactive::Signal;
use std::{cell::Cell, rc::Rc};

const NONE: Modifiers = Modifiers {
    shift: false,
    command: false,
    word: false,
    control: false,
    alt: false,
    super_key: false,
};
const CTRL: Modifiers = Modifiers {
    command: true,
    word: true,
    ..NONE
};
const CTRL_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..CTRL
};

fn press(ui: &mut Ui, key: Key, modifiers: Modifiers) -> bool {
    let text = match &key {
        Key::Character(c) if !modifiers.command => Some(c.clone()),
        Key::Space => Some(" ".into()),
        _ => None,
    };
    let changed = ui.key(KeyEvent {
        key,
        text,
        modifiers,
        physical_ascii: None,
        repeat: false,
    });
    ui.prepare().unwrap();
    changed
}
fn letter(c: &str) -> Key {
    Key::Character(c.into())
}
fn type_text(ui: &mut Ui, text: &str) {
    for c in text.chars() {
        let key = if c == ' ' {
            Key::Space
        } else {
            letter(&c.to_string())
        };
        press(ui, key, NONE);
    }
}
fn undo(ui: &mut Ui) -> bool {
    press(ui, letter("z"), CTRL)
}
fn input(value: &Signal<String>) -> Element {
    Element::input(value.clone(), 16., 0, InputStyle::default())
}
fn button(clicks: &Rc<Cell<u32>>) -> Element {
    let clicks = clicks.clone();
    let style = ButtonStyle {
        normal: 0,
        hover: 0,
        pressed: 0,
        radius: 0.,
    };
    Element::button("ok", 16., 0, (80., 30.), style, move || {
        clicks.set(clicks.get() + 1)
    })
}
fn checkbox(value: &Signal<bool>) -> Element {
    let (read, write) = (value.clone(), value.clone());
    Element::checkbox(
        move || read.get(),
        CheckboxStyle::default(),
        move |on| write.set(on),
    )
}
fn mount(children: impl IntoIterator<Item = Element>) -> Ui {
    let mut ui = Ui::new(Element::column(children, 8.), 0);
    ui.layout((400., 300.)).unwrap();
    ui
}
fn id(ui: &Ui, index: usize) -> Option<fused_core::NodeId> {
    Some(ui.root().children()[index].id())
}
fn hover(ui: &mut Ui, index: usize) {
    let r = ui.root().children()[index].bounds();
    ui.pointer(Move(r.x + r.width / 2., r.y + r.height / 2.));
}
fn editor(text: &str) -> (Ui, Signal<String>) {
    let value = Signal::new(text.to_owned());
    let mut ui = mount([input(&value)]);
    let first = id(&ui, 0);
    ui.set_focus(first);
    (ui, value)
}

#[test]
fn disabled_button_ignores_input_until_it_is_enabled() {
    let clicks = Rc::new(Cell::new(0));
    let off = Signal::new(true);
    let read = off.clone();
    let mut ui = mount([button(&clicks).disabled(move || read.get())]);
    let frames = Rc::new(Cell::new(0));
    let sink = frames.clone();
    ui.on_redraw_ready(Rc::new(move || sink.set(sink.get() + 1)));
    hover(&mut ui, 0);
    assert_eq!(ui.cursor(), Cursor::Default);
    ui.pointer(Press);
    ui.pointer(Release);
    assert!(!press(&mut ui, Key::Tab, NONE), "nothing to focus");
    assert_eq!((clicks.get(), ui.focused()), (0, None));

    off.set(false);
    assert_eq!(frames.get(), 1);
    assert_eq!(ui.cursor(), Cursor::Pointer, "the pointer is still over it");
    ui.pointer(Press);
    ui.pointer(Release);
    assert_eq!(clicks.get(), 1);

    // Disabling between press and release cancels the click.
    ui.pointer(Press);
    off.set(true);
    ui.pointer(Release);
    off.set(false);
    ui.pointer(Release);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn tab_continues_from_a_control_that_became_disabled() {
    let clicks = Rc::new(Cell::new(0));
    let off = Signal::new(false);
    let read = off.clone();
    let mut ui = mount([
        button(&clicks),
        button(&clicks).disabled(move || read.get()),
        button(&clicks).disabled(|| true),
        button(&clicks),
    ]);
    let middle = id(&ui, 1);
    ui.set_focus(middle);
    off.set(true);
    assert!(!press(&mut ui, Key::Space, NONE));
    assert_eq!(clicks.get(), 0);
    press(&mut ui, Key::Tab, NONE);
    assert_eq!(ui.focused(), id(&ui, 3), "skips the disabled neighbour");
    ui.set_focus(middle);
    assert_eq!(ui.focused(), None);
}

#[test]
fn disabled_input_stops_editing_and_composition() {
    let value = Signal::new("a".to_owned());
    let off = Signal::new(false);
    let read = off.clone();
    let mut ui = mount([input(&value).disabled(move || read.get())]);
    let first = id(&ui, 0);
    ui.set_focus(first);
    ui.ime(ImeEvent::Compose("に".into(), None));
    assert!(ui.ime_area().is_some());
    off.set(true);
    ui.prepare().unwrap();
    assert!(ui.ime_area().is_none());
    assert!(!ui.ime(ImeEvent::Commit("に".into())));
    type_text(&mut ui, "b");
    assert!(!undo(&mut ui));
    assert_eq!(value.get(), "a");
    // The application can still change the text.
    value.set("c".into());
    ui.prepare().unwrap();
    assert_eq!(ui.root().children()[0].text().unwrap(), "c");
    off.set(false);
    type_text(&mut ui, "d");
    assert_eq!(value.get(), "cd");
}

#[test]
fn checkbox_toggles_with_the_mouse_and_space() {
    let value = Signal::new(false);
    let mut ui = mount([checkbox(&value)]);
    let bounds = ui.root().children()[0].bounds();
    assert_eq!((bounds.width, bounds.height), (18., 18.));
    hover(&mut ui, 0);
    ui.pointer(Press);
    ui.pointer(Release);
    assert!(value.get());
    assert_eq!(ui.root().children()[0].checked(), Some(true));
    assert_eq!(ui.focused(), id(&ui, 0));
    assert!(!press(&mut ui, Key::Enter, NONE));
    assert!(press(&mut ui, Key::Space, NONE));
    assert!(!value.get());
    value.set(true);
    assert_eq!(ui.root().children()[0].checked(), Some(true));
}

#[test]
fn checkbox_follows_its_value_and_not_the_click() {
    let asked = Rc::new(Cell::new(None));
    let sink = asked.clone();
    let mut ui = mount([Element::checkbox(
        || true,
        CheckboxStyle::default(),
        move |on| sink.set(Some(on)),
    )]);
    hover(&mut ui, 0);
    ui.pointer(Press);
    ui.pointer(Release);
    assert_eq!(asked.get(), Some(false));
    assert_eq!(ui.root().children()[0].checked(), Some(true));
}

#[test]
fn undo_steps_back_by_words_and_redo_returns() {
    let (mut ui, value) = editor("");
    type_text(&mut ui, "one two");
    assert!(undo(&mut ui));
    assert_eq!(value.get(), "one ");
    undo(&mut ui);
    assert_eq!(value.get(), "");
    assert!(!undo(&mut ui), "nothing left");
    assert!(press(&mut ui, letter("y"), CTRL));
    assert!(press(&mut ui, letter("z"), CTRL_SHIFT));
    assert_eq!(value.get(), "one two");
    assert!(!press(&mut ui, letter("y"), CTRL));
    undo(&mut ui);
    type_text(&mut ui, "x");
    assert_eq!(value.get(), "one x");
    assert!(
        !press(&mut ui, letter("y"), CTRL),
        "a new edit drops the undone steps"
    );
}

#[test]
fn undo_restores_the_selection_it_replaced() {
    let (mut ui, value) = editor("привет");
    press(&mut ui, letter("a"), CTRL);
    type_text(&mut ui, "да");
    assert_eq!(value.get(), "да");
    undo(&mut ui);
    assert_eq!(value.get(), "привет");
    type_text(&mut ui, "x");
    assert_eq!(value.get(), "x", "the whole text is selected again");
}

#[test]
fn undo_separates_erasing_and_caret_moves() {
    let (mut ui, value) = editor("abcd");
    press(&mut ui, Key::Backspace, NONE);
    press(&mut ui, Key::Backspace, NONE);
    press(&mut ui, Key::Home, NONE);
    type_text(&mut ui, "x");
    press(&mut ui, Key::Right, NONE);
    type_text(&mut ui, "y");
    assert_eq!(value.get(), "xayb");
    let mut seen = vec![];
    while undo(&mut ui) {
        seen.push(value.get());
    }
    assert_eq!(seen, ["xab", "ab", "abcd"]);
}

#[test]
fn undo_treats_a_composition_as_one_step() {
    let (mut ui, value) = editor("old");
    press(&mut ui, letter("a"), CTRL);
    ui.ime(ImeEvent::Compose("に".into(), None));
    ui.ime(ImeEvent::Compose("にほ".into(), None));
    ui.ime(ImeEvent::Commit("日本".into()));
    assert_eq!(value.get(), "日本");
    undo(&mut ui);
    assert_eq!(value.get(), "old");
    assert!(!undo(&mut ui));
}

#[test]
fn a_value_from_the_application_clears_the_history() {
    let (mut ui, value) = editor("");
    type_text(&mut ui, "sent");
    value.set(String::new());
    ui.prepare().unwrap();
    assert!(!undo(&mut ui));
    assert_eq!(value.get(), "");
}

fn click(ui: &mut Ui, (x, y): (f32, f32)) {
    ui.pointer(Move(x, y));
    ui.pointer(Press);
    ui.pointer(Release);
}

#[test]
fn a_label_acts_on_its_first_control() {
    let value = Signal::new(false);
    let off = Signal::new(false);
    let clicks = Rc::new(Cell::new(0));
    let read = off.clone();
    let text = || Element::label("text", 16., 0, (60., 30.));
    let mut ui = mount([
        Element::row(
            [
                checkbox(&value).disabled(move || read.get()),
                text(),
                button(&clicks),
            ],
            8.,
        )
        .labelled(),
        text(),
    ]);
    let label = &ui.root().children()[0];
    let target = label.children()[0].id();
    let r = label.children()[1].bounds();
    let point = (r.x + 5., r.y + 5.);
    let r = label.children()[2].bounds();
    let other = (r.x + 5., r.y + 5.);
    click(&mut ui, point);
    assert!(value.get());
    assert_eq!(ui.focused(), Some(target));
    assert_eq!(ui.cursor(), Cursor::Pointer);
    // The second control answers for itself.
    click(&mut ui, other);
    assert_eq!((value.get(), clicks.get()), (true, 1));
    // A press on the text must end on the same label.
    ui.pointer(Move(point.0, point.1));
    ui.pointer(Press);
    ui.pointer(Move(1., 1.));
    ui.pointer(Release);
    assert!(value.get());
    off.set(true);
    click(&mut ui, point);
    assert!(value.get());
    assert_eq!((ui.cursor(), ui.focused()), (Cursor::Default, None));
}

#[test]
fn a_label_focuses_an_input_without_moving_the_caret() {
    let value = Signal::new("abc".to_owned());
    let mut ui = mount([Element::column(
        [Element::label("Name", 16., 0, (60., 30.)), input(&value)],
        4.,
    )
    .labelled()]);
    let label = &ui.root().children()[0];
    let (r, target) = (label.children()[0].bounds(), label.children()[1].id());
    click(&mut ui, (r.x + 1., r.y + 1.));
    assert_eq!(ui.focused(), Some(target));
    assert_eq!(ui.cursor(), Cursor::Default);
    ui.pointer(Move(r.x + 50., r.y + 1.));
    type_text(&mut ui, "d");
    assert_eq!(value.get(), "abcd");
}

fn radio(signal: &Signal<u32>, value: u32) -> Element {
    let (read, write) = (signal.clone(), signal.clone());
    Element::radio(
        move || read.get() == value,
        CheckboxStyle::default(),
        move || write.set(value),
    )
    .radio_group(signal)
}

#[test]
fn radio_buttons_move_with_arrows_and_take_one_tab_stop() {
    let (size, color) = (Signal::new(2), Signal::new(9));
    let off = Signal::new(true);
    let locked = off.clone();
    let clicks = Rc::new(Cell::new(0));
    let mut ui = Ui::new(
        Element::column(
            [
                radio(&size, 1),
                radio(&size, 2),
                radio(&size, 3).disabled(move || locked.get()),
                radio(&color, 1),
                radio(&color, 2),
                button(&clicks),
            ],
            4.,
        ),
        0,
    );
    ui.layout((300., 300.)).unwrap();
    let ids: Vec<_> = ui.root().children().iter().map(Element::id).collect();
    let focused = |ui: &Ui| ids.iter().position(|id| Some(*id) == ui.focused());

    press(&mut ui, Key::Tab, NONE);
    assert_eq!(focused(&ui), Some(1), "the checked button");
    // The disabled third button is skipped, and the group wraps around.
    press(&mut ui, Key::Down, NONE);
    assert_eq!((focused(&ui), size.get()), (Some(0), 1));
    off.set(false);
    press(&mut ui, Key::Up, NONE);
    assert_eq!((focused(&ui), size.get()), (Some(2), 3));
    assert!(!press(&mut ui, Key::Enter, NONE));

    press(&mut ui, Key::Tab, NONE);
    assert_eq!(focused(&ui), Some(3), "the first, since none is checked");
    assert_eq!(color.get(), 9);
    press(&mut ui, Key::Space, NONE);
    assert_eq!(color.get(), 1);
    press(&mut ui, Key::Tab, NONE);
    assert_eq!(focused(&ui), Some(5));
    let shift = Modifiers {
        shift: true,
        ..NONE
    };
    press(&mut ui, Key::Tab, shift);
    assert_eq!(focused(&ui), Some(3));
    press(&mut ui, Key::Tab, shift);
    assert_eq!(focused(&ui), Some(2));
}

#[test]
fn a_checked_radio_button_does_not_report_a_change() {
    let changes = Rc::new(Cell::new(0));
    let on = Signal::new(false);
    let (read, count) = (on.clone(), changes.clone());
    let mut ui = Ui::new(
        Element::radio(
            move || read.get(),
            CheckboxStyle::default(),
            move || count.set(count.get() + 1),
        ),
        0,
    );
    ui.layout((100., 100.)).unwrap();
    press(&mut ui, Key::Tab, NONE);
    press(&mut ui, Key::Space, NONE);
    assert_eq!(changes.get(), 1);
    assert_eq!(ui.root().checked(), Some(false), "follows the state only");
    on.set(true);
    press(&mut ui, Key::Space, NONE);
    assert_eq!(changes.get(), 1);
    assert!(!press(&mut ui, Key::Down, NONE), "no group to move in");
}
