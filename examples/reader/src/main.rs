include!(concat!(env!("OUT_DIR"), "/fused.rs"));

fn main() -> Result<(), fused::prelude::WindowError> {
    fused::prelude::run("Fused · Field notes", (580, 640), app())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fused::prelude::{Application, PointerEvent::*};

    #[test]
    fn compiled_article_reflows_and_scrolls() {
        let mut ui = app();
        ui.layout((580., 640.)).unwrap();
        let reader = &ui.root().children()[1];
        // The full width inside the padding, with the proportions of the file.
        let picture = reader.children()[0].bounds();
        assert!((picture.width - 450.8).abs() < 0.1);
        assert!((picture.height - 450.8 * 520. / 1200.).abs() < 0.1);
        let lines = reader.children()[2].line_count().unwrap();
        assert!((reader.bounds().width - 498.8).abs() < 0.1);
        assert!((reader.bounds().height - 435.2).abs() < 0.1);
        assert!(reader.scroll_limit().1 > 0.);
        let before = reader.scroll_limit().1;
        let button = reader.children()[3].bounds();
        for event in [Move(button.x + 10., button.y + 10.), Press, Release] {
            ui.pointer(event);
        }
        ui.prepare().unwrap();
        assert!(ui.root().children()[1].scroll_limit().1 > before);
        ui.layout((340., 640.)).unwrap();
        let reader = &ui.root().children()[1];
        assert!(reader.children()[2].line_count().unwrap() > lines);
        ui.pointer(Move(170., 320.));
        assert!(ui.scroll_by(0., 120.));
        assert_eq!(ui.root().children()[1].scroll_offset().1, 120.);
    }
}
