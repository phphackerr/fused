use super::*;
use ::image::{ImageDecoder, ImageReader, metadata::Orientation};

/// Size in pixels after applying the rotation mark of a photo.
fn measure(path: &Path) -> std::result::Result<(u32, u32), String> {
    let error = |e: ::image::ImageError| match e {
        ::image::ImageError::Unsupported(_) => "only PNG and JPEG files are supported".to_owned(),
        e => e.to_string(),
    };
    let mut decoder = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|e| e.to_string())?
        .into_decoder()
        .map_err(error)?;
    let (width, height) = decoder.dimensions();
    let sideways = matches!(
        decoder.orientation().map_err(error)?,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    Ok(if sideways {
        (height, width)
    } else {
        (width, height)
    })
}

impl Generator<'_> {
    pub(super) fn image(&mut self, node: &Node, style: &Style) -> Result<TokenStream> {
        let src = node.src.unwrap_or_default();
        let path = self.directory.join(src);
        let (image_width, image_height) = measure(&path)
            .map_err(|e| Error::at(self.offset(src), format!("cannot use image `{src}`: {e}")))?;
        // `include_bytes!` resolves paths next to the generated file, so start
        // from the package like the build script does.
        let file = path.to_string_lossy().replace('\\', "/");
        let file = if path.is_absolute() {
            quote!(#file)
        } else {
            quote!(concat!(env!("CARGO_MANIFEST_DIR"), "/", #file))
        };
        self.files.push(path);
        let fit = style.fit.map(|fit| {
            let fit = match fit {
                ObjectFit::Fill => quote!(Fill),
                ObjectFit::Contain => quote!(Contain),
                ObjectFit::Cover => quote!(Cover),
            };
            quote!(.object_fit(::fused::prelude::ObjectFit::#fit))
        });
        let alt = node.alt.map(|alt| {
            let alt = join_lines(alt);
            quote!(.alt(#alt))
        });
        let radius = style.radius.unwrap_or_default();
        let shape = match style.background {
            Some(background) => Some(quote!(.surface(#background, #radius))),
            None => (radius > 0.).then(|| quote!(.rounded(#radius))),
        };
        let (width, height) = (dimension(style.width), dimension(style.height));
        Ok(quote!(
            ::fused::prelude::Element::image(include_bytes!(#file), (#image_width, #image_height))
                .dimensions(#width, #height) #fit #alt #shape
        ))
    }
}
