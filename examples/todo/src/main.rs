include!(concat!(env!("OUT_DIR"), "/fused.rs"));

type Items = Vec<(u32, String)>;

/// Add a trimmed title, ignoring blank input.
fn append(mut items: Items, id: u32, title: String) -> Items {
    let title = title.trim();
    if !title.is_empty() {
        items.push((id, title.to_owned()));
    }
    items
}

fn main() -> Result<(), fused::prelude::WindowError> {
    fused::prelude::run("Fused · To do", (520, 560), app())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fused::prelude::{Application, Element, Key, KeyEvent, Modifiers, Ui};

    fn press(ui: &mut Ui, key: Key, text: Option<&str>) {
        ui.key(KeyEvent {
            key,
            text: text.map(str::to_owned),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        ui.prepare().unwrap();
    }
    fn type_text(ui: &mut Ui, text: &str) {
        for c in text.chars() {
            press(ui, Key::Character(c.to_string()), Some(&c.to_string()));
        }
    }
    fn child(ui: &Ui, index: usize) -> &Element {
        &ui.root().children()[index]
    }
    fn titles(ui: &Ui) -> Vec<String> {
        child(ui, 2).children()[0]
            .children()
            .iter()
            .map(|row| row.children()[0].text().unwrap())
            .collect()
    }

    #[test]
    fn list_is_usable_without_a_mouse() {
        let mut ui = app();
        ui.layout((520., 560.)).unwrap();
        press(&mut ui, Key::Tab, None);
        press(&mut ui, Key::Enter, None);
        assert_eq!(titles(&ui).len(), 1, "blank input adds nothing");
        type_text(&mut ui, "купить чай");
        press(&mut ui, Key::Enter, None);
        assert_eq!(titles(&ui), ["Try the Tab key", "купить чай"]);
        assert_eq!(child(&ui, 1).children()[0].text().unwrap(), "");
        assert_eq!(child(&ui, 3).text().unwrap(), "2 left");
        // Typing continues in the same input after submitting.
        type_text(&mut ui, "b");
        assert_eq!(child(&ui, 1).children()[0].text().unwrap(), "b");
        // Input, Add, then the first Remove button.
        press(&mut ui, Key::Tab, None);
        press(&mut ui, Key::Tab, None);
        press(&mut ui, Key::Space, Some(" "));
        assert_eq!(titles(&ui), ["купить чай"]);
        assert_eq!(ui.focused(), None, "the removed button releases focus");
    }
}
