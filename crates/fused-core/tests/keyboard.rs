use fused_core::{
    Application, ButtonStyle, Clipboard, Cursor, Element, ImeEvent, InputStyle, Key, KeyEvent,
    Length, Modifiers, Overflow, PointerEvent::*, Ui,
};
use fused_reactive::Signal;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, Default)]
struct Memory(Rc<RefCell<Option<String>>>);
impl Clipboard for Memory {
    fn read(&mut self) -> Option<String> {
        self.0.borrow().clone()
    }
    fn write(&mut self, text: String) -> bool {
        self.0.replace(Some(text));
        true
    }
}

const NONE: Modifiers = Modifiers {
    shift: false,
    command: false,
    word: false,
    control: false,
    alt: false,
    super_key: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
const CTRL: Modifiers = Modifiers {
    command: true,
    word: true,
    ..NONE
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
fn type_text(ui: &mut Ui, text: &str) {
    for c in text.chars() {
        press(ui, Key::Character(c.into()), NONE);
    }
}
fn letter(c: &str) -> Key {
    Key::Character(c.into())
}
fn input(value: &Signal<String>) -> Element {
    Element::input(value.clone(), 16., 0, InputStyle::default())
}
fn button(action: impl FnMut() + 'static) -> Element {
    let style = ButtonStyle {
        normal: 0,
        hover: 0,
        pressed: 0,
        radius: 0.,
    };
    Element::button("ok", 16., 0, (80., 30.), style, action)
}
fn mount(children: impl IntoIterator<Item = Element>) -> Ui {
    let mut ui = Ui::new(Element::column(children, 8.), 0).with_clipboard(Memory::default());
    ui.layout((400., 300.)).unwrap();
    ui
}
/// An input that already has focus.
fn editor(text: &str) -> (Ui, Signal<String>) {
    let value = Signal::new(text.to_owned());
    let mut ui = mount([input(&value)]);
    let id = ui.root().children()[0].id();
    ui.set_focus(Some(id));
    (ui, value)
}

#[test]
fn typing_writes_the_signal_and_signal_writes_replace_the_text() {
    let (mut ui, value) = editor("");
    let bounds = ui.root().children()[0].bounds();
    assert_eq!(bounds.width, 200.);
    assert!(bounds.height > 16., "an empty input keeps its line height");
    type_text(&mut ui, "héй🙂");
    assert_eq!(value.get(), "héй🙂");
    press(&mut ui, Key::Backspace, NONE);
    assert_eq!(value.get(), "héй");
    value.set("new".into());
    // The next key must see the new value even before a frame is drawn.
    type_text(&mut ui, "!");
    assert_eq!(value.get(), "new!");
}

#[test]
fn a_value_with_line_breaks_is_not_rewritten_until_it_is_edited() {
    let (mut ui, value) = editor("a\nb");
    assert_eq!(ui.root().children()[0].text().unwrap(), "a b");
    press(&mut ui, Key::Left, NONE);
    assert_eq!(value.get(), "a\nb");
    type_text(&mut ui, "x");
    assert_eq!(value.get(), "a xb");
}

#[test]
fn words_selection_and_clipboard() {
    let (mut ui, value) = editor("one two");
    press(
        &mut ui,
        Key::Left,
        Modifiers {
            shift: true,
            ..CTRL
        },
    );
    press(&mut ui, letter("x"), CTRL);
    assert_eq!(value.get(), "one ");
    press(&mut ui, Key::Home, NONE);
    press(&mut ui, letter("v"), CTRL);
    assert_eq!(value.get(), "twoone ");
    press(&mut ui, letter("a"), CTRL);
    press(&mut ui, letter("c"), CTRL);
    press(&mut ui, Key::End, NONE);
    press(&mut ui, letter("v"), CTRL);
    assert_eq!(value.get(), "twoone twoone ");
    press(&mut ui, Key::Backspace, CTRL);
    assert_eq!(value.get(), "twoone ");
    press(&mut ui, Key::Home, NONE);
    press(&mut ui, Key::Right, SHIFT);
    press(&mut ui, Key::Delete, NONE);
    assert_eq!(value.get(), "woone ");
    assert!(
        !press(&mut ui, letter("q"), CTRL),
        "unknown shortcuts type nothing"
    );
    assert_eq!(value.get(), "woone ");
}

#[test]
fn pasted_line_breaks_become_spaces() {
    let value = Signal::new(String::new());
    let clipboard = Memory(Rc::new(RefCell::new(Some("a\r\nb\tc\u{7}".into()))));
    let mut ui = Ui::new(input(&value), 0).with_clipboard(clipboard);
    ui.layout((400., 300.)).unwrap();
    press(&mut ui, Key::Tab, NONE);
    press(&mut ui, letter("v"), CTRL);
    assert_eq!(value.get(), "a b c");
}

#[test]
fn tab_cycles_through_visible_controls_and_activates_buttons() {
    let show = Signal::new(true);
    let clicks = Rc::new(Cell::new(0));
    let sink = clicks.clone();
    let (source, value) = (show.clone(), Signal::new(String::new()));
    let field = value.clone();
    let mut ui = mount([
        button(move || sink.set(sink.get() + 1)),
        Element::when(move || source.get(), move || input(&field)),
        Element::label("text", 16., 0, (50., 20.)),
    ]);
    let first = ui.root().children()[0].id();
    let second = ui.root().children()[1].children()[0].id();
    assert!(!press(&mut ui, Key::Enter, NONE), "nothing is focused yet");
    press(&mut ui, Key::Tab, SHIFT);
    assert_eq!(ui.focused(), Some(second));
    press(&mut ui, Key::Tab, NONE);
    assert_eq!(ui.focused(), Some(first));
    press(&mut ui, Key::Enter, NONE);
    press(&mut ui, Key::Space, NONE);
    let held = KeyEvent {
        key: Key::Enter,
        text: None,
        modifiers: NONE,
        physical_ascii: None,
        repeat: true,
    };
    ui.key(held);
    assert_eq!(clicks.get(), 2, "holding a key presses once");
    press(&mut ui, Key::Tab, NONE);
    assert_eq!(ui.focused(), Some(second));
    show.set(false);
    ui.prepare().unwrap();
    assert_eq!(ui.focused(), None);
    assert!(ui.ime_area().is_none());
    press(&mut ui, Key::Tab, NONE);
    press(&mut ui, Key::Tab, NONE);
    assert_eq!(ui.focused(), Some(first));
}

#[test]
fn enter_submits_and_the_handler_can_clear_the_input() {
    let value = Signal::new(String::new());
    let log = Rc::new(RefCell::new(Vec::new()));
    let (text, sink) = (value.clone(), log.clone());
    let mut ui = mount([input(&value).on_submit(move || {
        sink.borrow_mut().push(text.get());
        text.set(String::new());
    })]);
    press(&mut ui, Key::Tab, NONE);
    for word in ["ab", "cd"] {
        type_text(&mut ui, word);
        press(&mut ui, Key::Enter, NONE);
    }
    assert_eq!(*log.borrow(), ["ab", "cd"]);
    assert_eq!(value.get(), "");
}

#[test]
fn pointer_places_the_caret_selects_and_moves_focus() {
    let value = Signal::new("hello world".to_owned());
    let mut ui = mount([input(&value), button(|| {})]);
    let field = ui.root().children()[0].bounds();
    let ok = ui.root().children()[1].bounds();
    let y = field.y + field.height / 2.;
    ui.pointer(Move(field.x + 2., y));
    assert_eq!(ui.cursor(), Cursor::Text);
    ui.pointer(Press);
    ui.pointer(Release);
    type_text(&mut ui, ">");
    assert_eq!(value.get(), ">hello world");
    // Drag from the left edge past the right edge to select everything.
    ui.pointer(Press);
    ui.pointer(Move(field.x + 500., y));
    ui.pointer(Release);
    type_text(&mut ui, "x");
    assert_eq!(value.get(), "x");
    ui.pointer(Move(ok.x + 5., ok.y + 5.));
    assert_eq!(ui.cursor(), Cursor::Pointer);
    ui.pointer(Press);
    ui.pointer(Release);
    assert_eq!(ui.focused(), Some(ui.root().children()[1].id()));
    ui.pointer(Move(1., 1.));
    ui.pointer(Press);
    assert_eq!(ui.focused(), None);
    assert!(ui.next_frame().is_none(), "no caret, no timer");
}

#[test]
fn double_click_selects_a_word() {
    let value = Signal::new("hello world".to_owned());
    let mut ui = mount([input(&value)]);
    let r = ui.root().children()[0].bounds();
    ui.pointer(Move(r.x + 14., r.y + r.height / 2.));
    for _ in 0..2 {
        ui.pointer(Press);
        ui.pointer(Release);
    }
    type_text(&mut ui, "J");
    assert_eq!(value.get(), "J world");
}

#[test]
fn composition_stays_out_of_the_signal_until_it_is_committed() {
    let (mut ui, value) = editor("ab");
    ui.ime(ImeEvent::Compose("にほ".into(), Some((6, 6))));
    ui.prepare().unwrap();
    assert_eq!(value.get(), "ab");
    assert!(
        !press(&mut ui, Key::Backspace, NONE),
        "the IME owns the keys"
    );
    assert!(ui.ime_area().is_some());
    ui.ime(ImeEvent::Compose(String::new(), None));
    ui.ime(ImeEvent::Commit("日本".into()));
    assert_eq!(value.get(), "ab日本");
    ui.ime(ImeEvent::Compose("x".into(), None));
    assert!(ui.ime_area().is_some(), "a hidden caret keeps the IME on");
    ui.window_focus(false);
    assert!(ui.next_frame().is_none());
    assert_eq!(value.get(), "ab日本");
}

#[test]
fn long_text_scrolls_to_keep_the_caret_visible() {
    let (mut ui, _) = editor("");
    let r = ui.root().children()[0].bounds();
    type_text(&mut ui, &"wide text ".repeat(12));
    let end = ui.ime_area().unwrap();
    assert!(end.x > r.x + r.width / 2. && end.x + end.width <= r.x + r.width);
    press(&mut ui, Key::Home, NONE);
    let start = ui.ime_area().unwrap();
    assert!((start.x - r.x - 8.).abs() < 1.);
}

#[test]
fn focus_scrolls_the_control_into_view() {
    let rows: Vec<_> = (0..12).map(|_| button(|| {})).collect();
    let list = Element::column(rows, 4.)
        .overflow(Overflow::Hidden, Overflow::Auto)
        .dimensions(Length::Px(200.), Length::Px(100.));
    let mut ui = Ui::new(list, 0);
    ui.layout((400., 300.)).unwrap();
    let visible = |ui: &Ui, index: usize| {
        let (view, r) = (ui.root().bounds(), ui.root().children()[index].bounds());
        r.y >= view.y - 0.01 && r.y + r.height <= view.y + view.height + 0.01
    };
    assert!(!visible(&ui, 11));
    press(&mut ui, Key::Tab, SHIFT);
    assert!(visible(&ui, 11));
    press(&mut ui, Key::Tab, NONE);
    assert!(visible(&ui, 0));
}

/// A focused text area with its caret at the end of the text.
fn area(text: &str) -> (Ui, Signal<String>) {
    let value = Signal::new(text.to_owned());
    let field = Element::textarea(value.clone(), 16., 0, InputStyle::default());
    let mut ui = mount([field]);
    let id = ui.root().children()[0].id();
    ui.set_focus(Some(id));
    (ui, value)
}
fn keys(ui: &mut Ui, keys: &[(Key, Modifiers)]) {
    for (key, modifiers) in keys {
        press(ui, key.clone(), *modifiers);
    }
}

#[test]
fn enter_breaks_lines_and_arrows_move_between_them() {
    let (mut ui, value) = area("");
    type_text(&mut ui, "abc");
    assert!(press(&mut ui, Key::Enter, NONE));
    press(&mut ui, Key::Enter, NONE);
    type_text(&mut ui, "def");
    assert_eq!(value.get(), "abc\n\ndef");
    // Through the empty line, keeping the column.
    keys(&mut ui, &[(Key::Up, NONE), (Key::Up, NONE)]);
    type_text(&mut ui, "1");
    assert_eq!(value.get(), "abc1\n\ndef");
    press(&mut ui, Key::Home, NONE);
    type_text(&mut ui, "2");
    press(&mut ui, Key::End, NONE);
    type_text(&mut ui, "3");
    assert_eq!(value.get(), "2abc13\n\ndef");
    press(&mut ui, Key::End, CTRL);
    type_text(&mut ui, "4");
    press(&mut ui, Key::Home, CTRL);
    type_text(&mut ui, "5");
    assert_eq!(value.get(), "52abc13\n\ndef4");
    // Select the first line with its break and replace it.
    keys(&mut ui, &[(Key::Home, NONE), (Key::Down, SHIFT)]);
    press(&mut ui, Key::Backspace, NONE);
    assert_eq!(value.get(), "\ndef4");
    press(&mut ui, letter("z"), CTRL);
    assert_eq!(value.get(), "52abc13\n\ndef4");
    assert!(!press(&mut ui, Key::Enter, CTRL));
}

#[test]
fn pasted_lines_are_kept_with_one_kind_of_break() {
    let clipboard = Memory(Rc::new(RefCell::new(Some("a\r\nb\rc\u{7}\td".into()))));
    let value = Signal::new("x\r\ny".to_owned());
    let field = Element::textarea(value.clone(), 16., 0, InputStyle::default());
    let mut ui = Ui::new(Element::column([field], 0.), 0).with_clipboard(clipboard);
    ui.layout((400., 300.)).unwrap();
    let id = ui.root().children()[0].id();
    ui.set_focus(Some(id));
    assert_eq!(value.get(), "x\r\ny", "showing a value does not change it");
    press(&mut ui, letter("v"), CTRL);
    assert_eq!(value.get(), "x\nya\nb\nc\td");
}

#[test]
fn a_text_area_shows_three_lines_and_scrolls_to_the_caret() {
    let (mut ui, value) = area("");
    let field = |ui: &Ui| {
        (
            ui.root().children()[0].bounds(),
            ui.root().children()[0].scroll_offset().1,
        )
    };
    let (r, _) = field(&ui);
    let line = ui.ime_area().unwrap().height;
    assert!((r.height - 3. * line - 16.).abs() <= 3., "{r:?} {line}");
    let inside = |ui: &Ui| {
        let caret = ui.ime_area().unwrap();
        caret.y >= r.y && caret.y + caret.height <= r.y + r.height
    };
    for _ in 0..9 {
        type_text(&mut ui, "a");
        press(&mut ui, Key::Enter, NONE);
        assert!(inside(&ui));
    }
    assert_eq!(field(&ui).0.height, r.height, "the box does not grow");
    let end = field(&ui).1;
    assert_eq!(end, ui.root().children()[0].scroll_limit().1);
    // The wheel scrolls the text and leaves the caret where it was.
    ui.pointer(Move(r.x + 20., r.y + 20.));
    assert!(ui.scroll_by(0., -1000.));
    assert_eq!(field(&ui).1, 0.);
    assert!(!inside(&ui));
    assert!(
        !ui.scroll_by(0., -10.),
        "an enclosing viewport takes the rest"
    );
    // A click after scrolling lands on the line under the pointer.
    ui.scroll_by(0., 2. * line);
    ui.pointer(Move(r.x + 100., r.y + 8. + line / 2.));
    ui.pointer(Press);
    ui.pointer(Release);
    type_text(&mut ui, "!");
    assert_eq!(value.get().lines().position(|l| l == "a!"), Some(2));
    press(&mut ui, Key::PageDown, NONE);
    assert!(inside(&ui));
    type_text(&mut ui, "?");
    let at = value.get().lines().position(|l| l.contains('?')).unwrap();
    assert!((3..=5).contains(&at), "{at}");
    press(&mut ui, Key::PageUp, NONE);
    type_text(&mut ui, "#");
    assert_eq!(value.get().lines().position(|l| l.contains('#')), Some(2));
    // Removing the text scrolls back.
    value.set(String::new());
    ui.prepare().unwrap();
    assert_eq!(field(&ui).1, 0.);
}

#[test]
fn long_lines_wrap_to_the_width_of_a_text_area() {
    let (mut ui, value) = area(&"word ".repeat(30));
    let limit = |ui: &Ui| ui.root().children()[0].scroll_limit().1;
    let narrow = limit(&ui);
    assert!(narrow > 0.);
    // Up moves by visible lines, so it stays in the only paragraph.
    press(&mut ui, Key::Up, NONE);
    type_text(&mut ui, "#");
    let at = value.get().find('#').unwrap();
    assert!(at > 0 && at < 150, "{at}");
    let field = Element::textarea(value.clone(), 16., 0, InputStyle::default())
        .dimensions(Length::Percent(100.), Length::Auto);
    let page = Element::column([field], 0.).dimensions(Length::Percent(100.), Length::Auto);
    let mut ui = Ui::new(page, 0);
    ui.layout((400., 300.)).unwrap();
    assert!(limit(&ui) < narrow);
    ui.layout((200., 300.)).unwrap();
    assert!(limit(&ui) >= narrow);
}

#[test]
fn mouse_selects_across_lines_and_whole_lines() {
    let (mut ui, value) = area("one\ntwo\nsix");
    let r = ui.root().children()[0].bounds();
    let line = ui.ime_area().unwrap().height;
    let at = |n: f32| r.y + 8. + line * (n + 0.5);
    ui.pointer(Move(r.x + 9., at(0.)));
    ui.pointer(Press);
    ui.pointer(Move(r.x + 9., at(2.)));
    ui.pointer(Release);
    type_text(&mut ui, "-");
    assert_eq!(value.get(), "-six");
    press(&mut ui, letter("z"), CTRL);
    ui.pointer(Move(r.x + 12., at(1.)));
    for _ in 0..3 {
        ui.pointer(Press);
        ui.pointer(Release);
    }
    type_text(&mut ui, "2");
    let text = value.get();
    assert!(
        text.starts_with("one\n2") && text.ends_with("six"),
        "{text:?}"
    );
    assert!(!text.contains("two"));
}

#[test]
fn typing_in_a_tall_text_area_scrolls_the_page_to_the_caret() {
    let value = Signal::new("a\n".repeat(30));
    let field = Element::textarea(value.clone(), 16., 0, InputStyle::default())
        .dimensions(Length::Px(150.), Length::Px(900.));
    let page = Element::column([field], 0.)
        .overflow(Overflow::Hidden, Overflow::Auto)
        .dimensions(Length::Px(200.), Length::Px(100.));
    let mut ui = Ui::new(page, 0);
    ui.layout((200., 100.)).unwrap();
    let id = ui.root().children()[0].id();
    ui.set_focus(Some(id));
    assert_eq!(ui.root().scroll_offset().1, 0.);
    type_text(&mut ui, "b");
    let (page, caret) = (ui.root().bounds(), ui.ime_area().unwrap());
    assert!(ui.root().scroll_offset().1 > 0.);
    assert!(caret.y >= page.y && caret.y + caret.height <= page.y + page.height + 0.1);
}

#[test]
fn failed_cut_preserves_text_and_selection() {
    struct Unavailable;
    impl Clipboard for Unavailable {
        fn read(&mut self) -> Option<String> {
            None
        }
        fn write(&mut self, _: String) -> bool {
            false
        }
    }

    let (ui, value) = editor("abc");
    let mut ui = ui.with_clipboard(Unavailable);
    press(&mut ui, letter("a"), CTRL);
    assert!(!press(&mut ui, letter("x"), CTRL));
    assert_eq!(value.get(), "abc");
    type_text(&mut ui, "x");
    assert_eq!(value.get(), "x");
}

#[test]
fn cancelling_preedit_restores_text_and_selection() {
    let (mut ui, value) = editor("abc");
    press(&mut ui, letter("a"), CTRL);
    ui.ime(ImeEvent::Compose("\u{306b}".into(), Some((3, 3))));
    assert_eq!(value.get(), "abc");
    ui.ime(ImeEvent::Compose(String::new(), None));
    assert_eq!(value.get(), "abc");
    type_text(&mut ui, "x");
    assert_eq!(value.get(), "x");
}

#[test]
fn ime_commit_notifies_once_and_can_be_undone() {
    for clear_before_commit in [false, true] {
        let (mut ui, value) = editor("abc");
        let observed = Rc::new(RefCell::new(Vec::new()));
        let sink = observed.clone();
        let signal = value.clone();
        let _subscription = fused_reactive::Subscription::new(move || {
            sink.borrow_mut().push(signal.get());
        });

        press(&mut ui, letter("a"), CTRL);
        ui.ime(ImeEvent::Compose("\u{306b}".into(), Some((3, 3))));
        if clear_before_commit {
            ui.ime(ImeEvent::Compose(String::new(), None));
        }
        ui.ime(ImeEvent::Commit("\u{65e5}\u{672c}".into()));
        assert_eq!(*observed.borrow(), ["abc", "\u{65e5}\u{672c}"]);
        assert!(press(&mut ui, letter("z"), CTRL));
        assert_eq!(value.get(), "abc");
        type_text(&mut ui, "x");
        assert_eq!(value.get(), "x");
    }
}
