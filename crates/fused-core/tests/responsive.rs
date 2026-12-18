use fused_core::{
    Application, ButtonStyle, Distribution, Element, Length,
    Length::{Auto, Percent, Px},
    Overflow, Placement,
    PointerEvent::*,
    Ui, Wrap,
};
use fused_reactive::Signal;
use std::{cell::Cell, rc::Rc};

#[test]
fn measured_text_reflows_on_resize_and_content_change() {
    let value = Signal::new("Short".to_owned());
    let input = value.clone();
    let label = Element::bound_text(move || input.get(), 18., 0, (0., 0.)).dimensions(Auto, Auto);
    let mut ui = Ui::new(
        Element::column([label], 0.)
            .dimensions(Percent(100.), Auto)
            .padded(10.),
        0,
    );
    ui.layout((180., 600.)).unwrap();
    let first = ui.root().children()[0].bounds();
    assert!(first.width > 0. && first.width < 160. && first.height > 0.);
    value.set("Изменение ширины окна переносит этот текст на новые строки.".to_owned());
    ui.prepare().unwrap();
    let narrow = ui.root().children()[0].bounds();
    let lines = ui.root().children()[0].line_count().unwrap();
    assert!(
        narrow.width <= 160. && narrow.height > first.height && lines > 1,
        "{narrow:?} lines={lines}"
    );
    assert!(narrow.height >= first.height * lines as f32 - 2.);
    ui.layout((950., 600.)).unwrap();
    assert_eq!(ui.root().children()[0].line_count(), Some(1));
    assert_eq!(ui.root().children()[0].bounds().height, first.height);
    value.set("Short".to_owned());
    ui.prepare().unwrap();
    assert_eq!(ui.root().children()[0].bounds().width, first.width);
}

#[test]
fn long_tokens_and_hard_breaks_wrap() {
    let mut ui = Ui::new(
        Element::text_label("abcdefghijklmnopqrstuvwxyz0123456789\n東京", 18., 0)
            .dimensions(Px(72.), Auto),
        0,
    );
    ui.layout((240., 600.)).unwrap();
    assert!(ui.root().line_count().unwrap() > 2);
    assert!(ui.root().bounds().height > 54.);
}

#[test]
fn percentages_use_parent_content_box() {
    let child = Element::column([], 0.).dimensions(Percent(50.), Percent(25.));
    let mut ui = Ui::new(
        Element::column([child], 0.)
            .dimensions(Percent(80.), Percent(50.))
            .padded(10.),
        0,
    );
    for (w, h) in [(500., 400.), (800., 600.)] {
        ui.layout((w, h)).unwrap();
        let rect = ui.root().children()[0].bounds();
        assert_eq!(rect.width, (w * 0.8 - 20.) / 2.);
        assert_eq!(rect.height, (h * 0.5 - 20.) / 4.);
    }
}

fn click(ui: &mut Ui, x: f32, y: f32) {
    for event in [Move(x, y), Press, Release] {
        ui.pointer(event);
    }
}

#[test]
fn scrolling_moves_hit_targets_clips_and_clamps_after_resize() {
    let clicks = Rc::new(Cell::new(0));
    let sink = clicks.clone();
    let button = Element::button(
        "go",
        16.,
        0,
        (80., 40.),
        ButtonStyle {
            normal: 1,
            hover: 2,
            pressed: 3,
            radius: 0.,
        },
        move || sink.set(sink.get() + 1),
    );
    let spacer = Element::column([], 0.).dimensions(Px(80.), Px(100.));
    let mut ui = Ui::new(
        Element::column([spacer, button], 0.)
            .dimensions(Px(100.), Percent(50.))
            .overflow(Overflow::Visible, Overflow::Auto),
        0,
    );
    ui.layout((200., 200.)).unwrap();
    assert_eq!(ui.root().scroll_limit(), (0., 40.));
    click(&mut ui, 100., 165.);
    assert_eq!(clicks.get(), 0);
    assert!(!ui.scroll_by(0., 100.));
    ui.pointer(Move(100., 100.));
    assert!(ui.scroll_by(0., 100.));
    assert!(!ui.scroll_by(0., 5.));
    assert_eq!(ui.root().scroll_offset(), (0., 40.));
    click(&mut ui, 100., 130.);
    assert_eq!(clicks.get(), 1);
    ui.layout((200., 400.)).unwrap();
    assert_eq!(ui.root().scroll_offset(), (0., 0.));
}

#[test]
fn inner_scroll_consumes_delta_before_ancestor() {
    let block = || Element::column([], 0.).dimensions(Px(100.), Px(160.));
    let inner = Element::column([block()], 0.)
        .dimensions(Px(100.), Px(100.))
        .overflow(Overflow::Visible, Overflow::Auto);
    let mut ui = Ui::new(
        Element::column([inner, block()], 0.)
            .dimensions(Px(100.), Px(120.))
            .overflow(Overflow::Visible, Overflow::Auto),
        0,
    );
    ui.layout((100., 120.)).unwrap();
    ui.pointer(Move(50., 30.));
    ui.scroll_by(0., 80.);
    assert_eq!(ui.root().children()[0].scroll_offset().1, 60.);
    assert_eq!(ui.root().scroll_offset().1, 20.);
}

#[test]
fn placement_padding_grow_and_border_compose() {
    let block = || {
        Element::column([], 0.)
            .dimensions(Px(50.), Px(20.))
            .bordered(1., 7)
    };
    let mut ui = Ui::new(
        Element::column(
            [
                block().grow(1.),
                Element::column([], 0.)
                    .dimensions(Px(50.), Px(20.))
                    .bordered(2., 9),
            ],
            10.,
        )
        .dimensions(Px(200.), Px(100.))
        .padded_sides(10., 20., 30., 40.)
        .align_items(Placement::Start)
        .justify_content(Distribution::End),
        0,
    );
    ui.layout((400., 300.)).unwrap();
    // The 200x100 root is centered in the viewport.
    let root = ui.root().bounds();
    assert_eq!((root.x, root.y), (100., 100.));
    let kids = ui.root().children();
    // Cross axis is horizontal: Start keeps children at the left padding edge.
    assert_eq!(kids[0].bounds().x, 140.);
    assert_eq!(kids[1].bounds().x, 140.);
    // Content box is 60px high (100 - 10 - 30 padding); the 50px stack plus
    // grow(1) on the first child consumes all of it, so End adds nothing.
    assert_eq!(kids[0].bounds().y, 110.);
    assert_eq!(kids[0].bounds().height, 30.);
    assert_eq!(kids[1].bounds().y, 150.);
    assert_eq!(kids[1].bounds().height, 20.);
    let row = Element::row(
        [
            Element::column([], 0.)
                .dimensions(Px(50.), Px(20.))
                .grow(1.),
            Element::column([], 0.).dimensions(Px(50.), Px(20.)),
        ],
        0.,
    )
    .dimensions(Px(200.), Px(20.));
    let mut ui = Ui::new(row, 0);
    ui.layout((400., 300.)).unwrap();
    assert_eq!(ui.root().children()[0].bounds().width, 150.);
    assert_eq!(ui.root().children()[1].bounds().width, 50.);
    assert_eq!(ui.root().children()[1].bounds().x, 250.);
}

#[test]
fn horizontal_thumb_drag_uses_logical_pixels_and_releases_capture() {
    let item = || Element::column([], 0.).dimensions(Px(100.), Px(60.));
    let mut ui = Ui::new(
        Element::row([item(), item()], 0.)
            .dimensions(Px(100.), Px(60.))
            .overflow(Overflow::Auto, Overflow::Hidden),
        0,
    );
    ui.layout((100., 60.)).unwrap();
    assert_eq!(ui.root().scroll_limit(), (100., 0.));
    for event in [
        Move(12., 55.),
        Press,
        Move(58., 55.),
        Release,
        Move(12., 55.),
    ] {
        ui.pointer(event);
    }
    assert_eq!(ui.root().scroll_offset(), (100., 0.));
    assert_eq!(ui.root().children()[1].bounds().x, 0.);
    assert!(ui.scroll_by(-100., 0.));
    assert_eq!(ui.root().scroll_offset(), (0., 0.));
}

#[test]
fn margin_minmax_align_self_and_wrap_compose() {
    let box_ = || Element::column([], 0.).dimensions(Px(40.), Px(20.));
    // auto margins on the cross axis center the child like CSS does.
    let centered = box_().margin(Px(5.), Length::Auto, Px(5.), Length::Auto);
    let mut ui = Ui::new(
        Element::column([centered], 0.)
            .dimensions(Px(200.), Px(100.))
            .align_items(Placement::Start)
            .justify_content(Distribution::Start),
        0,
    );
    ui.layout((400., 300.)).unwrap();
    let child = ui.root().children()[0].bounds();
    // Root is centered at x=100; (200 - 40) / 2 = 80 of auto margin per side.
    assert_eq!(child.x, 180.);
    assert_eq!(child.y, 105.);
    // min/max clamp an oversized child.
    let clamped = box_()
        .dimensions(Px(500.), Px(500.))
        .min_size(Px(10.), Px(10.))
        .max_size(Px(60.), Px(30.));
    let mut ui = Ui::new(
        Element::column([clamped], 0.).dimensions(Px(200.), Px(100.)),
        0,
    );
    ui.layout((400., 300.)).unwrap();
    let child = ui.root().children()[0].bounds();
    assert_eq!((child.width, child.height), (60., 30.));
    // align-self overrides the container's align-items on the cross axis.
    let end = box_().align_self(Placement::End);
    let mut ui = Ui::new(
        Element::column([box_(), end], 0.)
            .dimensions(Px(200.), Px(100.))
            .align_items(Placement::Start),
        0,
    );
    ui.layout((400., 300.)).unwrap();
    let kids = ui.root().children();
    assert_eq!(kids[0].bounds().x, 100.);
    assert_eq!(kids[1].bounds().x, 100. + 200. - 40.);
    // flex-wrap + row-gap/column-gap: two 120px items wrap inside 200px.
    let item = || Element::column([], 0.).dimensions(Px(120.), Px(20.));
    let mut ui = Ui::new(
        Element::row([item(), item()], 0.)
            .dimensions(Px(200.), Px(100.))
            .flex_wrap(Wrap::Wrap)
            .align_content(Distribution::Start)
            .gap_axes(10., 15.),
        0,
    );
    ui.layout((400., 300.)).unwrap();
    let kids = ui.root().children();
    assert_eq!(kids[1].bounds().y, kids[0].bounds().y + 20. + 15.);
}
