//! Turns font outlines into small coverage images.
use crate::TextSmoothing;
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    instance::{LocationRef, NormalizedCoord, Size},
    outline::{DrawSettings, HintingInstance, HintingOptions, OutlinePen, SmoothMode, Target},
};
use vello::peniko::FontData;
use zeno::{Command, Join, Mask, Stroke, Style, Transform, Vector};

/// Horizontal glyph positions are rounded to this fraction of a pixel.
pub const STEPS: i32 = 4;

/// How the edges of a glyph are smoothed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Smoothing {
    /// The same coverage for the whole pixel.
    Gray,
    /// Separate coverage for the red, green and blue stripes of a pixel.
    Rgb,
    /// The same for displays with stripes in the opposite order.
    Bgr,
}

impl Smoothing {
    /// Resolve the choice of the application. The system settings are read
    /// every time, so that their changes appear with the next frame.
    pub fn new(choice: TextSmoothing) -> Self {
        match choice {
            TextSmoothing::System => Self::system().0,
            TextSmoothing::Subpixel => Self::system().1,
            TextSmoothing::Gray => Self::Gray,
        }
    }

    /// The smoothing chosen in the system settings, and the order of stripes.
    fn system() -> (Self, Self) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            let read = |action| {
                let mut value = 0u32;
                // SAFETY: these queries write one 32-bit value.
                let ok = unsafe { SystemParametersInfoW(action, 0, (&raw mut value).cast(), 0) };
                (ok != 0).then_some(value)
            };
            let bgr = read(SPI_GETFONTSMOOTHINGORIENTATION) == Some(FE_FONTSMOOTHINGORIENTATIONBGR);
            let stripes = if bgr { Self::Bgr } else { Self::Rgb };
            let clear_type = read(SPI_GETFONTSMOOTHING).is_some_and(|on| on != 0)
                && read(SPI_GETFONTSMOOTHINGTYPE) == Some(FE_FONTSMOOTHINGCLEARTYPE);
            (if clear_type { stripes } else { Self::Gray }, stripes)
        }
        #[cfg(not(windows))]
        (Self::Gray, Self::Rgb)
    }
}

/// A font at one size and style.
#[derive(Clone, Debug)]
pub struct Face {
    pub font: FontData,
    /// Device pixels per em.
    pub size: f32,
    /// Position on the axes of a variable font.
    pub coords: Vec<i16>,
    /// Slant in degrees for a font without an italic face.
    pub skew: f32,
    /// Thicken a font without a bold face.
    pub embolden: bool,
}

/// Coverage of one glyph, four bytes per pixel.
pub struct Bitmap {
    /// From the origin of the glyph to the left edge.
    pub left: i32,
    /// From the baseline to the top edge. It is negative above the baseline.
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Whether some glyphs of the font have colors of their own, like emoji.
pub fn has_color(font: &FontData) -> bool {
    use skrifa::raw::{TableProvider, types::Tag};
    FontRef::from_index(font.data.as_ref(), font.index).is_ok_and(|font| {
        [b"COLR", b"CBDT", b"sbix"]
            .iter()
            .any(|tag| font.data_for_tag(Tag::new(tag)).is_some())
    })
}

/// Prepared grid fitting for one [`Face`].
pub struct Scaler {
    coords: Vec<NormalizedCoord>,
    hinting: Option<HintingInstance>,
}

impl Scaler {
    pub fn new(face: &Face) -> Self {
        let coords: Vec<_> = face
            .coords
            .iter()
            .map(|&bits| NormalizedCoord::from_bits(bits))
            .collect();
        let hinting = FontRef::from_index(face.font.data.as_ref(), face.font.index)
            .ok()
            .and_then(|font| {
                HintingInstance::new(
                    &font.outline_glyphs(),
                    Size::new(face.size),
                    LocationRef::new(&coords),
                    // Fit strokes to pixels vertically and keep the widths.
                    HintingOptions::from(Target::Smooth {
                        mode: SmoothMode::Lcd,
                        symmetric_rendering: false,
                        preserve_linear_metrics: true,
                    }),
                )
                .ok()
            });
        Self { coords, hinting }
    }

    /// Draw a glyph moved right by `step` out of [`STEPS`] parts of a pixel.
    /// Returns `None` for blank glyphs.
    pub fn render(&self, face: &Face, id: u32, step: i32, smoothing: Smoothing) -> Option<Bitmap> {
        let font = FontRef::from_index(face.font.data.as_ref(), face.font.index).ok()?;
        let glyph = font.outline_glyphs().get(GlyphId::new(id))?;
        let settings = match &self.hinting {
            Some(hinting) => DrawSettings::hinted(hinting, false),
            None => DrawSettings::unhinted(Size::new(face.size), LocationRef::new(&self.coords)),
        };
        let mut path = Path {
            skew: face.skew.to_radians().tan(),
            commands: Vec::new(),
        };
        glyph.draw(settings, &mut path).ok()?;
        if path.commands.is_empty() {
            return None;
        }
        let columns = if smoothing == Smoothing::Gray { 1 } else { 3 };
        let place =
            Transform::translation(step as f32 / STEPS as f32, 0.).then_scale(columns as f32, 1.);
        let mut mask = Coverage::draw(&path.commands, Style::default(), place);
        if face.embolden {
            let edge = Stroke {
                width: face.size / 24.,
                join: Join::Round,
                ..Stroke::default()
            };
            let edge = Coverage::draw(&path.commands, edge.into(), place);
            mask = mask.union(&edge);
        }
        if mask.width == 0 || mask.height == 0 {
            return None;
        }
        Some(match smoothing {
            Smoothing::Gray => mask.gray(),
            Smoothing::Rgb => mask.stripes([0, 1, 2]),
            Smoothing::Bgr => mask.stripes([2, 1, 0]),
        })
    }
}

/// Collects an outline with the y axis pointing down.
struct Path {
    skew: f32,
    commands: Vec<Command>,
}

impl Path {
    fn point(&self, x: f32, y: f32) -> Vector {
        Vector::new(x + y * self.skew, -y)
    }
}

impl OutlinePen for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.commands.push(Command::MoveTo(self.point(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.commands.push(Command::LineTo(self.point(x, y)));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (control, end) = (self.point(cx, cy), self.point(x, y));
        self.commands.push(Command::QuadTo(control, end));
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (a, b, end) = (self.point(ax, ay), self.point(bx, by), self.point(x, y));
        self.commands.push(Command::CurveTo(a, b, end));
    }
    fn close(&mut self) {
        self.commands.push(Command::Close);
    }
}

/// One byte of coverage per sample. A pixel has one or three samples.
struct Coverage {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    samples: Vec<u8>,
}

impl Coverage {
    fn draw(path: &[Command], style: Style, place: Transform) -> Self {
        let (samples, area) = Mask::new(path).style(style).transform(Some(place)).render();
        Self {
            left: area.left,
            top: area.top,
            width: area.width as i32,
            height: area.height as i32,
            samples,
        }
    }

    fn at(&self, x: i32, y: i32) -> u8 {
        let (x, y) = (x - self.left, y - self.top);
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return 0;
        }
        self.samples[(y * self.width + x) as usize]
    }

    fn union(&self, other: &Self) -> Self {
        let (left, top) = (self.left.min(other.left), self.top.min(other.top));
        let right = (self.left + self.width).max(other.left + other.width);
        let bottom = (self.top + self.height).max(other.top + other.height);
        let samples = (top..bottom)
            .flat_map(|y| (left..right).map(move |x| self.at(x, y).max(other.at(x, y))))
            .collect();
        Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
            samples,
        }
    }

    fn gray(&self) -> Bitmap {
        Bitmap {
            left: self.left,
            top: self.top,
            width: self.width as u32,
            height: self.height as u32,
            pixels: self.samples.iter().flat_map(|&v| [v; 4]).collect(),
        }
    }

    /// Three samples become one pixel. Each stripe also takes a part of its
    /// neighbors, otherwise the letters get visible color fringes.
    fn stripes(&self, order: [i32; 3]) -> Bitmap {
        // The sum is 256.
        const FILTER: [u32; 3] = [85, 86, 85];
        let left = (self.left - 1).div_euclid(3);
        let right = (self.left + self.width + 1 + 2).div_euclid(3);
        let mut pixels = Vec::with_capacity(((right - left) * self.height * 4) as usize);
        for y in self.top..self.top + self.height {
            for x in left..right {
                for stripe in order {
                    let center = x * 3 + stripe;
                    let sum: u32 = (-1..)
                        .zip(FILTER)
                        .map(|(offset, weight)| u32::from(self.at(center + offset, y)) * weight)
                        .sum();
                    pixels.push((sum >> 8) as u8);
                }
                pixels.push(0);
            }
        }
        Bitmap {
            left,
            top: self.top,
            width: (right - left) as u32,
            height: self.height as u32,
            pixels,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(smoothing: Smoothing, left: f32, right: f32) -> Bitmap {
        let columns = if smoothing == Smoothing::Gray { 1. } else { 3. };
        let path = [
            Command::MoveTo(Vector::new(left, -2.)),
            Command::LineTo(Vector::new(right, -2.)),
            Command::LineTo(Vector::new(right, 0.)),
            Command::LineTo(Vector::new(left, 0.)),
            Command::Close,
        ];
        let mask = Coverage::draw(&path, Style::default(), Transform::scale(columns, 1.));
        match smoothing {
            Smoothing::Gray => mask.gray(),
            Smoothing::Rgb => mask.stripes([0, 1, 2]),
            Smoothing::Bgr => mask.stripes([2, 1, 0]),
        }
    }

    fn pixel(bitmap: &Bitmap, x: i32) -> [u8; 3] {
        let i = ((x - bitmap.left) * 4) as usize;
        [bitmap.pixels[i], bitmap.pixels[i + 1], bitmap.pixels[i + 2]]
    }

    #[test]
    fn stripes_cover_their_own_part_of_a_pixel() {
        // The right two thirds of pixel 1 and all of pixel 2.
        let rgb = square(Smoothing::Rgb, 1. + 1. / 3., 3.);
        assert_eq!((rgb.top, rgb.height), (-2, 2));
        let [r, g, b] = pixel(&rgb, 1);
        assert!(r < g && g < b, "{r} {g} {b}");
        assert_eq!(pixel(&rgb, 2)[0], 255);
        let bgr = square(Smoothing::Bgr, 1. + 1. / 3., 3.);
        assert_eq!(pixel(&bgr, 1), [b, g, r]);
    }

    #[test]
    fn gray_uses_one_value_for_a_pixel() {
        let gray = square(Smoothing::Gray, 0.5, 2.);
        let [r, g, b] = pixel(&gray, 0);
        assert!(r == g && g == b && (120..136).contains(&r), "{r}");
        assert_eq!(pixel(&gray, 1), [255; 3]);
    }

    #[test]
    fn filtering_keeps_the_weight_of_a_stroke() {
        let stroke = square(Smoothing::Rgb, 1., 2.);
        let sum: u32 = stroke.pixels.iter().map(|&v| u32::from(v)).sum();
        // Two rows of one solid pixel with three stripes.
        assert!((1500..=1530).contains(&sum), "{sum}");
    }
}
