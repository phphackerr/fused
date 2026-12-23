#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Format {
    Png,
    Jpeg,
    WebP,
}

impl Format {
    pub const ALL: [Self; 3] = [Self::Png, Self::Jpeg, Self::WebP];

    pub fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Png => "No loss of quality",
            Self::Jpeg => "Small files, for photos",
            Self::WebP => "Smaller still, for the web",
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/fused.rs"));

fn main() -> Result<(), fused::prelude::WindowError> {
    fused::prelude::run("Fused · Settings", (460, 440), app())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fused::prelude::{Application, Element, Key, KeyEvent, PointerEvent::*, Ui, snapshot};

    fn all<'a>(node: &'a Element, test: &dyn Fn(&Element) -> bool, out: &mut Vec<&'a Element>) {
        if test(node) {
            out.push(node)
        }
        for child in node.children() {
            all(child, test, out)
        }
    }
    fn radios(ui: &Ui) -> Vec<&Element> {
        let mut out = Vec::new();
        all(ui.root(), &|node| node.checked().is_some(), &mut out);
        out
    }
    fn chosen(ui: &Ui) -> Vec<bool> {
        radios(ui).iter().filter_map(|r| r.checked()).collect()
    }
    fn text<'a>(ui: &'a Ui, text: &str) -> &'a Element {
        let mut out = Vec::new();
        let test = |node: &Element| node.text().as_deref() == Some(text);
        all(ui.root(), &test, &mut out);
        out[0]
    }

    #[test]
    fn rows_inside_blocks_stretch_across_the_section() {
        let mut ui = app();
        ui.layout((460., 440.)).unwrap();
        let name = text(&ui, "PNG").bounds();
        let about = text(&ui, "No loss of quality").bounds();
        // The page and the section have 24 and 16 pixels of padding.
        assert_eq!(radios(&ui)[0].bounds().x, 40.);
        assert!(name.x > 40. && name.x < 80.);
        assert!((about.x + about.width - 420.).abs() < 0.5, "{about:?}");
    }

    #[test]
    fn a_group_that_spans_components_is_one_tab_stop() {
        let mut ui = app();
        ui.layout((460., 440.)).unwrap();
        ui.key(KeyEvent::new(Key::Tab));
        let first = radios(&ui)[0].id();
        assert_eq!(ui.focused(), Some(first));
        ui.key(KeyEvent::new(Key::Down));
        ui.prepare().unwrap();
        assert_eq!(chosen(&ui), [false, true, false]);
        assert_eq!(ui.focused(), Some(radios(&ui)[1].id()));
        // The text next to the button works as well.
        let r = text(&ui, "WebP").bounds();
        for event in [Move(r.x + 2., r.y + 2.), Press, Release] {
            ui.pointer(event);
        }
        ui.prepare().unwrap();
        assert_eq!(chosen(&ui), [false, false, true]);
        ui.key(KeyEvent::new(Key::Tab));
        assert_eq!(ui.focused(), Some(text(&ui, "Choose a folder…").id()));
    }

    #[test]
    fn components_and_slots_inherit_the_text_color() {
        let mut ui = app();
        // Machines without a suitable GPU cannot draw the picture.
        let Some(picture) = snapshot(&mut ui, (460, 440), 1.).unwrap() else {
            return;
        };
        for label in ["Format", "PNG", "Not chosen"] {
            let r = text(&ui, label).bounds();
            let brightest = (r.y as u32..(r.y + r.height) as u32)
                .flat_map(|y| (r.x as u32..(r.x + r.width) as u32).map(move |x| (x, y)))
                .map(|(x, y)| picture.pixels[((y * picture.width + x) * 4) as usize])
                .max();
            assert!(brightest > Some(180), "{label}: {brightest:?}");
        }
    }
}
