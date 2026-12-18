include!(concat!(env!("OUT_DIR"), "/fused.rs"));

fn main() -> Result<(), fused::prelude::WindowError> {
    fused::prelude::run("Fused · Tasks", (520, 620), app())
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
    fn task_state_follows_key_and_branches_unmount() {
        let mut ui = app();
        ui.layout((520., 620.)).unwrap();
        let first = [2, 0, 0, 0];
        let last = [2, 0, 0, 2];
        let id = get(&ui, &first).id();
        let buttons = get(&ui, &[2, 0, 0, 0, 1]);
        let left = buttons.children()[0].bounds();
        let right = buttons.children()[1].bounds();
        assert_eq!(left.x - buttons.bounds().x, 4.);
        assert_eq!(right.x - left.x - left.width, 8.);
        assert_eq!(left.y, right.y);
        click(&mut ui, &[2, 0, 0, 0, 1, 0]);
        assert_eq!(
            get(&ui, &first).children()[0].text().unwrap(),
            "Done · Review layout"
        );
        click(&mut ui, &[1, 1]);
        assert_eq!(get(&ui, &last).id(), id);
        assert_eq!(
            get(&ui, &last).children()[0].text().unwrap(),
            "Done · Review layout"
        );
        click(&mut ui, &[2, 0, 0, 1, 1, 1]);
        assert_eq!(
            get(&ui, &first).children()[0].text().unwrap(),
            "Open · Ship release"
        );
        assert_eq!(get(&ui, &[1, 0, 0]).text().unwrap(), "2 tasks");
        assert_eq!(get(&ui, &[2, 0, 0, 1]).id(), id);
        click(&mut ui, &[1, 2]);
        assert!(get(&ui, &[2]).children().is_empty());
        click(&mut ui, &[1, 2]);
        assert_ne!(get(&ui, &[2, 0, 0, 1]).id(), id);
        assert_eq!(
            get(&ui, &[2, 0, 0, 1, 0]).text().unwrap(),
            "Open · Review layout"
        );
    }
}
