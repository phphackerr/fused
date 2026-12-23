//! Images compiled into the application.
use super::{Canvas, Content, Element, Length, Rc, Rect, RefCell};
use crate::{ObjectFit, task::spawn};
use fused_renderer::Image;
use fused_style::Corner;
use std::{collections::HashMap, rc::Weak};

/// Decoded once and shared by every element that shows the same file.
type Slot = RefCell<Option<Image>>;
type Shared = Rc<Slot>;

thread_local! {
    static LOADED: RefCell<HashMap<(usize, usize), Weak<Slot>>> =
        RefCell::default();
}

pub(super) struct Picture {
    image: Shared,
    /// Natural size in logical pixels.
    pub size: (f32, f32),
    fit: ObjectFit,
    alt: String,
}

fn load(bytes: &'static [u8]) -> Shared {
    let key = (bytes.as_ptr() as usize, bytes.len());
    LOADED.with_borrow_mut(|loaded| {
        if let Some(image) = loaded.get(&key).and_then(Weak::upgrade) {
            return image;
        }
        let image = Shared::default();
        loaded.retain(|_, image| image.strong_count() > 0);
        loaded.insert(key, Rc::downgrade(&image));
        let target = Rc::downgrade(&image);
        // Finished work requests a frame, which draws the image.
        spawn(move || Image::decode(bytes)).then(move |result| match result.flatten() {
            Ok(image) => {
                if let Some(target) = target.upgrade() {
                    target.replace(Some(image));
                }
            }
            Err(error) => eprintln!("cannot decode an image: {error}"),
        });
        image
    })
}

/// Area covered by the whole image. It can exceed `area` for `Cover`.
fn fitted(fit: ObjectFit, (width, height): (f32, f32), area: Rect) -> Rect {
    let (x, y) = (area.width / width, area.height / height);
    let scale = match fit {
        ObjectFit::Fill => return area,
        ObjectFit::Contain => x.min(y),
        ObjectFit::Cover => x.max(y),
    };
    let (width, height) = (width * scale, height * scale);
    Rect {
        x: area.x + (area.width - width) / 2.,
        y: area.y + (area.height - height) / 2.,
        width,
        height,
    }
}

impl Picture {
    pub fn draw(&self, canvas: &mut Canvas, area: Rect, corner: Corner) {
        if let Some(image) = &*self.image.borrow() {
            let target = fitted(self.fit, self.size, area);
            canvas.clipped_to(area, corner, |canvas| canvas.draw_image(image, target));
        }
    }
}

impl Element {
    /// A PNG, JPEG or WebP file with its size in pixels. The file is decoded in the
    /// background, and the element keeps its place meanwhile.
    pub fn image(bytes: &'static [u8], size: (u32, u32)) -> Self {
        let size = (size.0.max(1) as f32, size.1.max(1) as f32);
        let picture = Picture {
            image: load(bytes),
            size,
            fit: ObjectFit::default(),
            alt: String::new(),
        };
        Self::new(Content::Image(picture), size.0, size.1).dimensions(Length::Auto, Length::Auto)
    }

    /// How an image fills a box with other proportions.
    pub fn object_fit(mut self, fit: ObjectFit) -> Self {
        if let Content::Image(picture) = &mut self.content {
            picture.fit = fit;
        }
        self
    }

    /// Describe an image in words.
    pub fn alt(mut self, text: impl Into<String>) -> Self {
        if let Content::Image(picture) = &mut self.content {
            picture.alt = text.into();
        }
        self
    }

    pub fn alt_text(&self) -> Option<&str> {
        match &self.content {
            Content::Image(picture) => Some(&picture.alt),
            _ => None,
        }
    }

    /// Round the corners without painting a background.
    pub fn rounded(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_proportions_and_centers() {
        let area = Rect {
            x: 10.,
            y: 10.,
            width: 100.,
            height: 100.,
        };
        let size = |fit| {
            let r = fitted(fit, (40., 20.), area);
            (r.x, r.y, r.width, r.height)
        };
        assert_eq!(size(ObjectFit::Fill), (10., 10., 100., 100.));
        assert_eq!(size(ObjectFit::Contain), (10., 35., 100., 50.));
        assert_eq!(size(ObjectFit::Cover), (-40., 10., 200., 100.));
    }

    #[test]
    fn one_file_is_decoded_once() {
        static FILE: &[u8] = b"not an image";
        let first = load(FILE);
        assert!(Rc::ptr_eq(&first, &load(FILE)));
        drop(first);
        LOADED.with_borrow(|loaded| assert!(loaded.values().all(|i| i.strong_count() == 0)));
    }
}
