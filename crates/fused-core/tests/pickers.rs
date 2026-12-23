//! Sliders, drop-down lists and buttons with changing text.
use fused_core::{
    Application, ButtonStyle, Cursor, Element, Key, KeyEvent, Modifiers, PointerEvent::*,
    SelectStyle, SliderStyle, Ui,
};
use fused_reactive::Signal;
use std::{cell::Cell, rc::Rc};

fn press(ui: &mut Ui, key: Key) -> bool {
    let changed = ui.key(KeyEvent::new(key));
    ui.prepare().unwrap();
    changed
}
fn click(ui: &mut Ui, (x, y): (f32, f32)) {
    ui.pointer(Move(x, y));
    ui.pointer(Press);
    ui.pointer(Release);
    ui.prepare().unwrap();
}
fn mount(children: impl IntoIterator<Item = Element>) -> Ui {
    let mut ui = Ui::new(Element::column(children, 8.), 0);
    ui.layout((400., 300.)).unwrap();
    ui
}
fn child(ui: &Ui, index: usize) -> &Element {
    &ui.root().children()[index]
}
fn center(ui: &Ui, index: usize) -> (f32, f32) {
    let r = child(ui, index).bounds();
    (r.x + r.width / 2., r.y + r.height / 2.)
}
fn slider(value: &Signal<f32>, [min, max, step]: [f32; 3]) -> Element {
    let (read, write) = (value.clone(), value.clone());
    Element::slider(
        move || [read.get(), min, max, step],
        SliderStyle::default(),
        move |value| write.set(value),
    )
}
fn list(options: &Signal<Vec<String>>, index: &Signal<usize>) -> Element {
    let (options, read, write) = (options.clone(), index.clone(), index.clone());
    Element::select(
        move || options.get(),
        move || read.get(),
        16.,
        0,
        SelectStyle::default(),
        move |index| write.set(index),
    )
}
fn names(count: usize) -> Signal<Vec<String>> {
    Signal::new((0..count).map(|i| format!("option {i}")).collect())
}
fn button(clicks: &Rc<Cell<u32>>, text: &Signal<String>) -> Element {
    let (clicks, text) = (clicks.clone(), text.clone());
    let style = ButtonStyle {
        normal: 0,
        hover: 0,
        pressed: 0,
        radius: 0.,
    };
    Element::bound_button(
        move || text.get(),
        16.,
        0,
        (200., 30.),
        style,
        move || clicks.set(clicks.get() + 1),
    )
}

#[test]
fn a_slider_follows_the_pointer_in_steps() {
    let value = Signal::new(0.);
    let mut ui = mount([slider(&value, [0., 2., 0.5])]);
    let r = child(&ui, 0).bounds();
    assert_eq!((r.width, r.height), (160., 20.));
    let middle = center(&ui, 0);
    ui.pointer(Move(middle.0, middle.1));
    assert_eq!(ui.cursor(), Cursor::Pointer);
    assert_eq!(value.get(), 0., "moving over it changes nothing");
    ui.pointer(Press);
    assert_eq!(value.get(), 1.);
    // The drag continues outside the slider and stops at its ends.
    ui.pointer(Move(r.x + 500., r.y + 200.));
    assert_eq!(value.get(), 2.);
    ui.pointer(Move(r.x + 45., r.y));
    assert_eq!(value.get(), 0.5);
    ui.pointer(Release);
    ui.pointer(Move(r.x + 500., r.y));
    assert_eq!(value.get(), 0.5);
}

#[test]
fn a_slider_obeys_keys_and_its_range() {
    let value = Signal::new(3.);
    let off = Signal::new(false);
    let read = off.clone();
    let mut ui = mount([slider(&value, [0., 20., 1.]).disabled(move || read.get())]);
    press(&mut ui, Key::Tab);
    for (key, expected) in [
        (Key::Right, 4.),
        (Key::Down, 3.),
        (Key::PageUp, 13.),
        (Key::PageUp, 20.),
        (Key::Home, 0.),
        (Key::Left, 0.),
        (Key::End, 20.),
    ] {
        assert!(press(&mut ui, key));
        assert_eq!(value.get(), expected);
    }
    assert!(!press(&mut ui, Key::Enter));
    off.set(true);
    assert!(!press(&mut ui, Key::Left));
    let point = center(&ui, 0);
    click(&mut ui, point);
    assert_eq!(value.get(), 20.);
}

#[test]
fn a_label_focuses_its_slider_without_moving_it() {
    let value = Signal::new(5.);
    let text = Element::label("volume", 16., 0, (60., 30.));
    let row = Element::row([text, slider(&value, [0., 20., 1.])], 8.).labelled();
    let mut ui = mount([row]);
    let r = child(&ui, 0).children()[0].bounds();
    let id = child(&ui, 0).children()[1].id();
    click(&mut ui, (r.x + 5., r.y + 5.));
    assert_eq!(ui.focused(), Some(id));
    assert_eq!(value.get(), 5.);
}

#[test]
fn a_list_opens_and_takes_the_clicked_option() {
    let (options, index) = (names(3), Signal::new(1));
    let clicks = Rc::new(Cell::new(0));
    let text = Signal::new("under".to_owned());
    let mut ui = mount([list(&options, &index), button(&clicks, &text)]);
    assert_eq!(child(&ui, 0).text().unwrap(), "option 1");
    let below = center(&ui, 1);
    let point = center(&ui, 0);
    click(&mut ui, point);
    let area = ui.open_list().expect("the list is open");
    assert!(area.contains(below), "the list covers the button");
    let row = (area.height - 8.) / 3.;
    let last = (area.x + 20., area.y + 4. + row * 2.5);
    ui.pointer(Move(last.0, last.1));
    assert_eq!(ui.cursor(), Cursor::Pointer);
    click(&mut ui, last);
    assert_eq!((index.get(), clicks.get()), (2, 0));
    assert!(ui.open_list().is_none());
    assert_eq!(child(&ui, 0).text().unwrap(), "option 2");

    // A press elsewhere only closes the list.
    click(&mut ui, point);
    click(&mut ui, (1., 1.));
    assert!(ui.open_list().is_none());
    click(&mut ui, point);
    click(&mut ui, point);
    assert!(ui.open_list().is_none(), "a second click closes it");
    assert_eq!(index.get(), 2);
    click(&mut ui, below);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_list_obeys_keys() {
    let (options, index) = (names(3), Signal::new(0));
    let mut ui = mount([list(&options, &index)]);
    press(&mut ui, Key::Tab);
    press(&mut ui, Key::Down);
    assert_eq!(index.get(), 1, "a closed list changes at once");
    press(&mut ui, Key::Space);
    assert!(ui.open_list().is_some());
    press(&mut ui, Key::Down);
    press(&mut ui, Key::Down);
    assert_eq!(index.get(), 1, "an open list waits");
    press(&mut ui, Key::Escape);
    assert_eq!((index.get(), ui.open_list()), (1, None));
    press(&mut ui, Key::Enter);
    press(&mut ui, Key::End);
    press(&mut ui, Key::Enter);
    assert_eq!((index.get(), ui.open_list()), (2, None));
    let mut open = KeyEvent::new(Key::Down);
    open.modifiers = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    ui.key(open);
    assert!(ui.open_list().is_some());
    ui.window_focus(false);
    assert!(ui.open_list().is_none());
}

#[test]
fn a_long_list_stays_in_the_window_and_scrolls() {
    let (options, index) = (names(40), Signal::new(30));
    let mut ui = mount([list(&options, &index)]);
    let point = center(&ui, 0);
    click(&mut ui, point);
    let area = ui.open_list().unwrap();
    assert!(area.y >= 0. && area.y + area.height <= 300., "{area:?}");
    let first = (area.x + 10., area.y + 10.);
    ui.pointer(Move(first.0, first.1));
    // Far enough to reach the end from any position.
    for _ in 0..40 {
        ui.scroll(0., 40.);
    }
    assert!(!ui.scroll(0., 40.));
    ui.scroll(0., -40.);
    click(&mut ui, first);
    let rows = ((area.height - 8.) / 28.).round() as usize;
    assert!(
        index.get() < 40 - rows && index.get() > 25,
        "{}",
        index.get()
    );
}

#[test]
fn a_list_follows_its_options() {
    let (options, index) = (names(1), Signal::new(0));
    let mut ui = mount([list(&options, &index)]);
    let width = child(&ui, 0).bounds().width;
    options.set(vec!["a much longer option".into(), "b".into()]);
    ui.prepare().unwrap();
    assert!(child(&ui, 0).bounds().width > width);
    let point = center(&ui, 0);
    click(&mut ui, point);
    options.set(vec![]);
    ui.prepare().unwrap();
    assert!(ui.open_list().is_none());
    click(&mut ui, point);
    assert!(ui.open_list().is_none(), "nothing to show");
    assert_eq!(child(&ui, 0).text().unwrap(), "");
}

#[test]
fn button_text_changes_without_losing_the_button() {
    let clicks = Rc::new(Cell::new(0));
    let text = Signal::new("start".to_owned());
    let mut ui = mount([button(&clicks, &text)]);
    text.set("stop".into());
    ui.prepare().unwrap();
    assert_eq!(child(&ui, 0).text().unwrap(), "stop");
    let point = center(&ui, 0);
    click(&mut ui, point);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_snapshot_shows_the_open_list_over_the_window() {
    let (options, index) = (names(3), Signal::new(0));
    let mut ui = mount([list(&options, &index)]);
    let point = center(&ui, 0);
    click(&mut ui, point);
    let area = ui.open_list().unwrap();
    let Some(picture) = fused_core::snapshot(&mut ui, (400, 300), 2.).unwrap() else {
        return;
    };
    assert_eq!((picture.width, picture.height), (800, 600));
    assert_eq!(picture.pixels.len(), 800 * 600 * 4);
    let at = |x: f32, y: f32| {
        let i = ((y * 2.) as usize * 800 + (x * 2.) as usize) * 4;
        &picture.pixels[i..i + 3]
    };
    assert_eq!(at(2., 2.), [0, 0, 0]);
    // The first row is highlighted and the last is not.
    let right = area.x + area.width - 8.;
    assert_eq!(at(right, area.y + 10.), [0x3b, 0x82, 0xf6]);
    assert_eq!(at(right, area.y + area.height - 8.), [255, 255, 255]);
}
