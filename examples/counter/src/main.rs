include!(concat!(env!("OUT_DIR"), "/fused.rs"));

fn main() -> Result<(), fused::prelude::WindowError> {
    fused::prelude::run("Fused · Compiled counter", (540, 480), app())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fused::prelude::{Application, PointerEvent::*};

    #[test]
    fn generated_counter_has_isolated_reactive_state() {
        let mut ui = app();
        let other = app();
        ui.layout((540., 480.)).unwrap();
        let button = &ui.root().children()[2];
        let id = button.id();
        let rect = button.bounds();
        assert_eq!((rect.width, rect.height), (180., 48.));
        assert_eq!(ui.background(), 0xf7f6f1);
        for event in [Move(rect.x + 5., rect.y + 5.), Press, Release] {
            ui.pointer(event);
        }
        let nodes = ui.root().children();
        assert_eq!(nodes[2].id(), id);
        assert_eq!(nodes[1].text().as_deref(), Some("1"));
        assert_eq!(nodes[3].text().as_deref(), Some("Doubled: 2"));
        assert_eq!(other.root().children()[1].text().as_deref(), Some("0"));
    }
}
