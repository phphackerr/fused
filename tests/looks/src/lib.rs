//! Pictures of everything that a component can look like.
include!(concat!(env!("OUT_DIR"), "/fused.rs"));

use fused::prelude::*;

/// A glow behind the page.
fn sky(canvas: &mut Canvas, area: Rect) {
    let glow = Paint::Gradient(Gradient {
        shape: GradientShape::Circle {
            at: (0., 0.),
            radius: 60.,
        },
        stops: vec![(0., 0xffffff), (1., 0xffffffff)],
    });
    canvas.fill(area, Corner::Round(0.), &glow);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (240, 360);

    fn find<'a>(element: &'a Element, text: &str) -> Option<&'a Element> {
        if element.text().as_deref() == Some(text) {
            return Some(element);
        }
        let mut children = element.children().iter();
        children.find_map(|child| find(child, text))
    }

    /// The child of the root at this place.
    fn child(ui: &Ui, index: usize) -> Rect {
        ui.root().children()[index].bounds()
    }

    fn middle(area: Rect) -> (f32, f32) {
        (area.x + area.width / 2., area.y + area.height / 2.)
    }

    fn click(ui: &mut Ui, (x, y): (f32, f32)) {
        ui.pointer(PointerEvent::Move(x, y));
        ui.pointer(PointerEvent::Press);
        ui.pointer(PointerEvent::Release);
        ui.prepare().unwrap();
    }

    fn at(picture: &Snapshot, (x, y): (f32, f32)) -> [u8; 3] {
        let i = (y as usize * picture.width as usize + x as usize) * 4;
        picture.pixels[i..i + 3].try_into().unwrap()
    }

    fn near(picture: &Snapshot, place: (f32, f32), color: [u8; 3], what: &str) {
        let found = at(picture, place);
        let close = found.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 8);
        assert!(close, "{what}: expected {color:?}, found {found:?}");
    }

    fn save(picture: &Snapshot, name: &str) {
        if let Ok(folder) = std::env::var("LOOKS_FOLDER") {
            let path = std::path::Path::new(&folder).join(format!("{name}.rgba"));
            std::fs::write(path, &picture.pixels).unwrap();
        }
    }

    #[test]
    fn a_still_picture_shows_everything_at_rest() {
        let mut ui = app();
        let Some(picture) = snapshot(&mut ui, SIZE, 1.).unwrap() else {
            return;
        };
        save(&picture, "rest");
        near(&picture, (0., 0.), [253, 253, 253], "the glow begins white");
        near(&picture, (80., 1.), [0, 0, 0], "and ends within its radius");
        let plate = child(&ui, 1);
        let (left, top) = (plate.x, plate.y);
        near(&picture, (left + 3., top + 3.), [0; 3], "a cut corner");
        near(&picture, (left + 8., top + 8.), [128, 0, 0], "half of red");
        near(&picture, (left + 80., top), [160, 64, 64], "a faint border");
        let blood = child(&ui, 2);
        near(&picture, (blood.x + 40., blood.y + 2.), [240, 0, 0], "top");
        near(
            &picture,
            (blood.x + 40., blood.y + 37.),
            [16, 0, 0],
            "bottom",
        );
        near(&picture, (blood.x + 16., blood.y + 14.), [255; 3], "a path");
        let late = child(&ui, 7);
        near(
            &picture,
            (late.x + 2., late.y + 2.),
            [255, 255, 0],
            "it came",
        );
    }

    #[test]
    fn sliders_and_switches_have_their_own_shapes() {
        let mut ui = app();
        let Some(off) = snapshot(&mut ui, SIZE, 1.).unwrap() else {
            return;
        };
        let row = child(&ui, 3);
        let switch = Rect { width: 50., ..row };
        let (_, y) = middle(row);
        near(&off, (switch.x + 13., y), [128; 3], "thumb on the left");
        near(&off, (switch.x + 37., y), [32; 3], "background");
        click(&mut ui, middle(switch));
        let on = snapshot(&mut ui, SIZE, 1.).unwrap().unwrap();
        save(&on, "on");
        near(&on, (switch.x + 37., y), [255; 3], "thumb on the right");
        near(&on, (switch.x + 13., y), [96, 0, 0], "checked background");
        near(&on, (switch.x + 25., row.y), [192, 0, 0], "checked border");
        let range = row.x + 60.;
        near(&on, (range + 1., y), [252, 0, 2], "the gradient begins red");
        near(&on, (range + 38., y), [158, 0, 97], "on its way to blue");
        near(&on, (range + 50., y), [255; 3], "thumb");
        near(
            &on,
            (range + 45., y - 6.),
            [0; 3],
            "a diamond, not a circle",
        );
        near(&on, (range + 80., y), [64; 3], "the rest of the track");
    }

    #[test]
    fn looks_change_over_time() {
        let mut ui = app();
        let frame = |ui: &mut Ui, seconds| snapshot_at(ui, SIZE, 1., seconds).unwrap();
        let Some(first) = frame(&mut ui, 10.) else {
            return;
        };
        let late = child(&ui, 7);
        near(&first, middle(late), [0; 3], "it has not appeared yet");
        let half = frame(&mut ui, 10.5).unwrap();
        save(&half, "half");
        near(
            &half,
            (late.x + 52., late.y + 2.),
            [128, 128, 0],
            "half of it",
        );
        near(
            &half,
            (late.x + 47., late.y + 2.),
            [0; 3],
            "beside its place",
        );
        let done = frame(&mut ui, 11.).unwrap();
        near(
            &done,
            (late.x + 2., late.y + 2.),
            [255, 255, 0],
            "in its place",
        );

        let blood = child(&ui, 2);
        let top = (blood.x + 40., blood.y + 2.);
        ui.pointer(PointerEvent::Move(middle(blood).0, middle(blood).1));
        frame(&mut ui, 11.);
        let half = at(&frame(&mut ui, 11.1).unwrap(), top);
        assert!(half[0] > 20 && half[1] > 60, "between two colors: {half:?}");
        near(&frame(&mut ui, 11.2).unwrap(), top, [0, 240, 0], "hovered");
        ui.pointer(PointerEvent::Press);
        frame(&mut ui, 12.);
        let pressed = frame(&mut ui, 12.3).unwrap();
        save(&pressed, "pressed");
        near(&pressed, top, [0; 3], "a pressed button is smaller");
        near(
            &pressed,
            (top.0 + 10., blood.y + 11.),
            [0, 244, 0],
            "but there",
        );
    }

    #[test]
    fn state_reaches_opacity_and_canvases() {
        let mut ui = app();
        let Some(before) = snapshot_at(&mut ui, SIZE, 1., 5.).unwrap() else {
            return;
        };
        let (veil, block) = (child(&ui, 4), child(&ui, 5));
        let corner = (veil.x + 2., veil.y + 2.);
        near(&before, corner, [0, 0, 255], "visible");
        near(&before, (block.x + 30., block.y + 5.), [0; 3], "narrow");
        for text in ["hide", "grow"] {
            let place = middle(find(ui.root(), text).unwrap().bounds());
            click(&mut ui, place);
        }
        let changed = snapshot_at(&mut ui, SIZE, 1., 6.).unwrap().unwrap();
        near(&changed, corner, [0, 0, 255], "the change only begins");
        near(&changed, (block.x + 30., block.y + 5.), [0, 255, 0], "wide");
        let half = snapshot_at(&mut ui, SIZE, 1., 6.5).unwrap().unwrap();
        near(&half, corner, [0, 0, 128], "half gone");
        let gone = snapshot_at(&mut ui, SIZE, 1., 7.).unwrap().unwrap();
        near(&gone, corner, [0; 3], "gone");
    }

    #[test]
    fn a_button_grows_around_its_text() {
        let mut ui = app();
        ui.layout((SIZE.0 as f32, SIZE.1 as f32)).unwrap();
        let bounds = child(&ui, 8);
        assert!((62. ..68.).contains(&bounds.width), "{bounds:?}");
        assert!((24. ..32.).contains(&bounds.height), "{bounds:?}");
    }

    #[test]
    fn a_button_can_hold_other_elements() {
        let mut ui = app();
        ui.layout((SIZE.0 as f32, SIZE.1 as f32)).unwrap();
        let place = middle(find(ui.root(), "Play 0").unwrap().bounds());
        click(&mut ui, place);
        assert!(find(ui.root(), "Play 1").is_some());
    }
}
