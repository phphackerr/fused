//! Run with cargo run -p fused --example native.
use fused::prelude::*;

const INK: u32 = 0x20201e;
const BUTTON: ButtonStyle = ButtonStyle {
    normal: 0xe4492b,
    hover: 0xf26548,
    pressed: 0xb63820,
    radius: 14.,
};

fn brand(canvas: &mut Canvas, area: Rect) {
    for (offset, w) in [(0., 22.), (8., 16.), (16., 10.)] {
        canvas.rounded_rect(
            Rect {
                x: area.x + 9.,
                y: area.y + 3. + offset,
                width: w,
                height: 5.,
            },
            2.,
            0xec5437,
        );
    }
}

fn counter() -> Ui {
    let count = Signal::new(0_u64);
    let input = count.clone();
    let doubled = Memo::new(move || input.get().saturating_mul(2));
    let display = count.clone();
    let root = Element::column(
        [
            Element::column(
                [
                    Element::paint((40., 26.), brand),
                    Element::label("Fused", 22., INK, (104., 26.)),
                ],
                4.,
            ),
            Element::bound_text(move || display.get().to_string(), 80., INK, (240., 102.)),
            Element::button(
                "+   Increment",
                17.,
                0xffffff,
                (180., 48.),
                BUTTON,
                move || count.update(|v| *v = v.saturating_add(1)),
            ),
            Element::bound_text(
                move || format!("Doubled: {}", doubled.get()),
                14.,
                0x676762,
                (230., 24.),
            ),
        ],
        16.,
    );
    Ui::new(root, 0xf7f6f1)
}

fn main() -> Result<(), WindowError> {
    run("Fused · Reactive counter", (540, 480), counter())
}

#[cfg(test)]
mod tests {
    use super::*;
    use PointerEvent::*;

    fn click(ui: &mut Ui, x: f32, y: f32) {
        ui.pointer(Move(x, y));
        ui.pointer(Press);
        ui.pointer(Release);
    }

    #[test]
    fn click_updates_only_bindings_and_resize_moves_target() {
        let mut ui = counter();
        ui.layout((540., 480.)).unwrap();
        let ids = |ui: &Ui| {
            ui.root()
                .children()
                .iter()
                .map(Element::id)
                .collect::<Vec<_>>()
        };
        let initial = ids(&ui);
        let values = |ui: &Ui| {
            ui.root()
                .children()
                .iter()
                .filter_map(Element::text)
                .collect::<Vec<_>>()
        };
        assert_eq!(values(&ui), ["0", "+   Increment", "Doubled: 0"]);
        click(&mut ui, 270., 300.);
        assert_eq!(values(&ui), ["1", "+   Increment", "Doubled: 2"]);
        ui.layout((1000., 720.)).unwrap();
        click(&mut ui, 270., 300.);
        assert_eq!(values(&ui)[0], "1");
        click(&mut ui, 500., 420.);
        assert_eq!(values(&ui), ["2", "+   Increment", "Doubled: 4"]);
        assert_eq!(ids(&ui), initial);
    }
}
