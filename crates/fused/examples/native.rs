//! Run with cargo run -p fused --example native.
use fused::prelude::*;

#[derive(Default)]
struct Counter {
    button: ButtonState,
    clicks: u64,
    rows: [Rect; 4],
}

fn centered(canvas: &mut Canvas, area: Rect, value: &str, size: f32, color: u32) {
    let text = canvas.shape(value, size);
    canvas.draw_text(
        &text,
        area.x + (area.width - text.width()) / 2.,
        area.y + (area.height - text.height()) / 2.,
        color,
    );
}

impl Application for Counter {
    fn background(&self) -> u32 {
        0xf7f6f1
    }

    fn layout(&mut self, viewport: (f32, f32)) -> Result<(), WindowError> {
        self.rows = centered_column(
            viewport,
            [(104., 26.), (240., 102.), (180., 48.), (230., 24.)],
            16.,
        )?;
        Ok(())
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let [brand, value, button, caption] = self.rows;
        let ink = 0x20201e;
        for (offset, w) in [(0., 22.), (8., 16.), (16., 10.)] {
            canvas.rounded_rect(
                Rect {
                    x: brand.x + 9.,
                    y: brand.y + 3. + offset,
                    width: w,
                    height: 5.,
                },
                2.,
                0xec5437,
            );
        }
        centered(
            canvas,
            Rect {
                x: brand.x + 30.,
                width: 74.,
                ..brand
            },
            "Fused",
            22.,
            ink,
        );
        centered(canvas, value, &self.clicks.to_string(), 80., ink);
        let color = if self.button.pressed(button) {
            0xb63820
        } else if self.pointing() {
            0xf26548
        } else {
            0xe4492b
        };
        canvas.rounded_rect(button, 14., color);
        centered(canvas, button, "+   Increment", 17., 0xffffff);
        centered(canvas, caption, "Native Rust counter", 14., 0x676762);
    }

    fn pointing(&self) -> bool {
        self.button.hovered(self.rows[2])
    }

    fn pointer(&mut self, event: PointerEvent) -> bool {
        let bounds = self.rows[2];
        let before = (self.pointing(), self.button.pressed(bounds));
        if self.button.update(event, bounds) {
            self.clicks = self.clicks.saturating_add(1);
            return true;
        }
        before != (self.pointing(), self.button.pressed(bounds))
    }
}

fn main() -> Result<(), WindowError> {
    run("Fused · Native counter", (540, 480), Counter::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use PointerEvent::*;

    fn click(counter: &mut Counter, x: f32, y: f32) {
        counter.pointer(Move(x, y));
        counter.pointer(Press);
        counter.pointer(Release);
    }

    #[test]
    fn hit_target_moves_with_the_layout() {
        let mut counter = Counter::default();
        counter.layout((540., 480.)).unwrap();
        click(&mut counter, 270., 300.);
        assert_eq!(counter.clicks, 1);
        counter.layout((1000., 720.)).unwrap();
        click(&mut counter, 270., 300.);
        assert_eq!(counter.clicks, 1);
        click(&mut counter, 500., 420.);
        assert_eq!(counter.clicks, 2);
    }
}
