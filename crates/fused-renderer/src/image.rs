//! Decoded pictures with smaller copies for sharp downscaling.
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::{io::Cursor, sync::Arc};
use vello::peniko::{Blob, ImageAlphaType, ImageData, ImageFormat};

/// The GPU atlas cannot hold larger pictures next to others.
const LARGEST: u32 = 4096;

/// A picture followed by copies of half the size of the previous one.
/// Sampling a much larger picture would skip pixels and shimmer.
#[derive(Clone)]
pub struct Image(Vec<ImageData>);

impl Image {
    /// Decode a PNG, JPEG or WebP file. Slow for photos, so call it off the UI thread.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let read = || {
            let mut decoder = ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()?
                .into_decoder()?;
            // Cameras store rotated photos together with a rotation mark.
            let orientation = decoder.orientation()?;
            let mut image = DynamicImage::from_decoder(decoder)?;
            image.apply_orientation(orientation);
            Ok::<_, image::ImageError>(image.into_rgba8())
        };
        let image = read().map_err(|e| e.to_string())?;
        let (width, height) = image.dimensions();
        let mut pixels = image.into_raw();
        // Averaging is only correct for colors multiplied by their alpha.
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let alpha = u32::from(pixel[3]);
            if alpha < 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
                }
            }
        }
        let mut level = (pixels, width, height);
        let mut levels = Vec::new();
        loop {
            let next = (level.1.max(level.2) > 1)
                .then(|| halve(&level.0, level.1 as usize, level.2 as usize));
            let (pixels, width, height) = level;
            if width.max(height) <= LARGEST {
                levels.push(ImageData {
                    data: Blob::new(Arc::new(pixels)),
                    format: ImageFormat::Rgba8,
                    alpha_type: ImageAlphaType::AlphaPremultiplied,
                    width,
                    height,
                });
            }
            match next {
                Some(next) => level = next,
                None => return Ok(Self(levels)),
            }
        }
    }

    /// Colors with separate alpha as RGBA bytes, with the width and height.
    /// Picks the smallest copy that covers a square of `side` pixels.
    pub fn pixels(&self, side: u32) -> (Vec<u8>, u32, u32) {
        let level = self.level(side.into(), side.into());
        let mut pixels = level.data.data().to_vec();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel[..3] {
                let color = (u32::from(*channel) * 255 + alpha / 2).checked_div(alpha);
                *channel = color.unwrap_or(0).min(255) as u8;
            }
        }
        (pixels, level.width, level.height)
    }

    /// The smallest copy that still covers a size in physical pixels.
    pub(crate) fn level(&self, width: f64, height: f64) -> &ImageData {
        let covers = |level: &&ImageData| {
            f64::from(level.width) >= width && f64::from(level.height) >= height
        };
        self.0.iter().rev().find(covers).unwrap_or(&self.0[0])
    }
}

/// Average each block of 2 by 2 pixels. An odd last row or column repeats.
fn halve(pixels: &[u8], width: usize, height: usize) -> (Vec<u8>, u32, u32) {
    let (w, h) = (width.div_ceil(2), height.div_ceil(2));
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let rows = [2 * y, (2 * y + 1).min(height - 1)];
        for x in 0..w {
            let columns = [2 * x, (2 * x + 1).min(width - 1)];
            for channel in 0..4 {
                let mut sum = 2;
                for row in rows {
                    for column in columns {
                        sum += u32::from(pixels[(row * width + column) * 4 + channel]);
                    }
                }
                out.push((sum / 4) as u8);
            }
        }
    }
    (out, w as u32, h as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::write_buffer_with_format(
            &mut out,
            pixels,
            width,
            height,
            image::ExtendedColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .unwrap();
        out.into_inner()
    }

    #[test]
    fn smaller_copies_average_visible_color() {
        // Opaque red next to transparent green, then a third column.
        let file = png(3, 1, &[255, 0, 0, 255, 0, 255, 0, 0, 0, 0, 255, 255]);
        let image = Image::decode(&file).unwrap();
        let sizes: Vec<_> = image.0.iter().map(|l| (l.width, l.height)).collect();
        assert_eq!(sizes, [(3, 1), (2, 1), (1, 1)]);
        assert_eq!(
            image.0[1].data.data(),
            [128, 0, 0, 128, 0, 0, 255, 255],
            "green is invisible and must not bleed"
        );
        assert_eq!(
            image.pixels(1),
            (vec![85, 0, 170, 192], 1, 1),
            "colors are separate from alpha again"
        );
        assert_eq!(image.level(2., 1.).width, 2);
        assert_eq!(image.level(2.5, 1.).width, 3);
        assert_eq!(image.level(100., 100.).width, 3);
    }

    #[test]
    fn photos_are_turned_upright() {
        let image = Image::decode(include_bytes!("../tests/rotated.jpg")).unwrap();
        let level = &image.0[0];
        assert_eq!((level.width, level.height), (8, 16));
        // Red on the left of the file ends up at the top.
        assert!(level.data.data()[0] > 200);
        assert!(level.data.data()[2] < 60);
    }

    #[test]
    fn damaged_files_are_errors() {
        let mut file = png(2, 2, &[9; 16]);
        assert!(Image::decode(b"text").is_err());
        file.truncate(file.len() / 2);
        assert!(Image::decode(&file).is_err());
    }
}
