include!(concat!(env!("OUT_DIR"), "/fused.rs"));

fn main() -> Result<(), fused::prelude::WindowError> {
    fused::prelude::run("Fused · Slot", (480, 420), app())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fused::prelude::{Application, Element, PointerEvent::*, Ui};

    fn get<'a>(ui: &'a Ui, path: &[usize]) -> &'a Element {
        path.iter()
            .fold(ui.root(), |node, &index| &node.children()[index])
    }

    fn click(ui: &mut Ui, path: &[usize]) {
        let r = get(ui, path).bounds();
        for e in [
            Move(r.x + r.width / 2., r.y + r.height / 2.),
            Press,
            Release,
        ] {
            ui.pointer(e);
        }
        ui.prepare().unwrap();
    }

    #[test]
    fn slot_inside_if_mounts_and_unmounts() {
        let mut ui = app();
        ui.layout((480., 420.)).unwrap();
        // Panel -> column -> [h1, when]; slot content lives under the when.
        let slot_path = [0, 1, 0, 0];
        assert_eq!(get(&ui, &slot_path).text().as_deref(), Some("} tail 0"));
        click(&mut ui, &[1]);
        assert!(get(&ui, &[0, 1]).children().is_empty());
        click(&mut ui, &[1]);
        assert_eq!(get(&ui, &slot_path).text().as_deref(), Some("} tail 2"));
        let panel = get(&ui, &[0]).bounds();
        let label = get(&ui, &slot_path).bounds();
        assert_eq!((panel.width, panel.height), (280., 160.));
        assert_eq!((label.width, label.height), (200., 30.));
    }
}
