//! Image layout. The file is 8 by 4 pixels in a 400 by 200 box to keep it small.
use fused_core::{Application, Element, Length, Ui};

static FILE: &[u8] = b"layout does not need the pixels";

fn image() -> Element {
    Element::image(FILE, (400, 200))
}
fn size(root: Element, viewport: (f32, f32), path: &[usize]) -> (f32, f32) {
    let mut ui = Ui::new(root, 0);
    ui.layout(viewport).unwrap();
    let node = path.iter().fold(ui.root(), |node, i| &node.children()[*i]);
    (node.bounds().width, node.bounds().height)
}

#[test]
fn images_keep_their_proportions() {
    use Length::{Auto, Percent, Px};
    type Edit = fn(Element) -> Element;
    let cases: [(&str, Edit, (f32, f32)); 9] = [
        ("natural", |i| i, (400., 200.)),
        ("width", |i| i.dimensions(Px(100.), Auto), (100., 50.)),
        ("height", |i| i.dimensions(Auto, Px(100.)), (200., 100.)),
        ("both", |i| i.dimensions(Px(90.), Px(80.)), (90., 80.)),
        (
            "percent",
            |i| i.dimensions(Percent(50.), Auto),
            (300., 150.),
        ),
        ("max width", |i| i.max_size(Px(100.), Auto), (100., 50.)),
        ("max height", |i| i.max_size(Auto, Px(50.)), (100., 50.)),
        (
            "max percent",
            |i| i.max_size(Percent(50.), Auto),
            (300., 150.),
        ),
        (
            "own ratio",
            |i| i.dimensions(Px(100.), Auto).aspect_ratio(1.),
            (100., 100.),
        ),
    ];
    for (name, edit, expected) in cases {
        let column = Element::column([edit(image())], 0.).dimensions(Px(600.), Px(500.));
        assert_eq!(size(column, (800., 600.), &[0]), expected, "{name}: column");
        let row = Element::row([edit(image())], 0.).dimensions(Px(600.), Px(500.));
        assert_eq!(size(row, (800., 600.), &[0]), expected, "{name}: row");
    }
}

#[test]
fn large_images_shrink_to_their_container() {
    use Length::{Auto, Percent, Px};
    let narrow = |e: Element| e.dimensions(Px(100.), Px(500.));
    for root in [
        narrow(Element::column([image()], 0.)),
        narrow(Element::row([image()], 0.)),
    ] {
        assert_eq!(size(root, (800., 600.), &[0]), (100., 50.));
    }
    // Through a container that takes its size from the image.
    let nested = Element::column([Element::column([image()], 0.)], 0.);
    assert_eq!(size(nested, (200., 600.), &[0, 0]), (200., 100.));
    let padded = Element::column([image()], 0.)
        .padded(10.)
        .dimensions(Percent(100.), Auto);
    assert_eq!(size(padded, (120., 600.), &[0]), (100., 50.));
}

#[test]
fn an_unreadable_image_keeps_its_place() {
    let mut ui = Ui::new(Element::column([image().alt("sea")], 0.), 0);
    ui.layout((800., 600.)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    ui.prepare().unwrap();
    ui.draw(&mut Default::default());
    let image = &ui.root().children()[0];
    assert_eq!(image.bounds().width, 400.);
    assert_eq!(image.alt_text(), Some("sea"));
}
