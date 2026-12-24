//! The poster of a plugin card for the media session of the OS, which decodes it while the UI waits and trusts it. So it
//! only gets what was decoded and scaled down here.

use std::io::Cursor;

use cinebox_core::PosterSize;
use image::{DynamicImage, ImageFormat};

use super::PictureError;

/// The size of the largest posters that the app loads from TMDB.
const MAX_WIDTH: u32 = PosterSize::W780.width();
const MAX_HEIGHT: u32 = MAX_WIDTH / 2 * 3;

/// A JPEG file.
pub(super) fn to_artwork(picture: DynamicImage) -> Result<Vec<u8>, PictureError> {
    let is_large = picture.width() > MAX_WIDTH || picture.height() > MAX_HEIGHT;
    let scaled = if is_large { picture.thumbnail(MAX_WIDTH, MAX_HEIGHT) } else { picture };

    let mut artwork = Cursor::new(Vec::new());
    let written = DynamicImage::from(scaled.into_rgb8()).write_to(&mut artwork, ImageFormat::Jpeg);
    written.map_err(PictureError::Encode)?;

    Ok(artwork.into_inner())
}

#[cfg(test)]
mod tests {
    use super::super::decode;
    use super::super::tests::file;
    use super::*;

    fn picture(width: u32, height: u32) -> Vec<u8> {
        file(DynamicImage::new_rgba8(width, height), ImageFormat::Png)
    }

    fn artwork_of(picture: &[u8]) -> Result<Vec<u8>, PictureError> {
        to_artwork(decode(picture)?)
    }

    fn size_of_artwork(picture: &[u8]) -> (u32, u32) {
        let artwork = artwork_of(picture).unwrap();
        let decoded = image::load_from_memory_with_format(&artwork, ImageFormat::Jpeg).unwrap();

        (decoded.width(), decoded.height())
    }

    #[test]
    fn a_large_poster_is_scaled_down_with_its_proportions() {
        assert_eq!(size_of_artwork(&picture(1_560, 2_340)), (780, 1_170));
        assert_eq!(size_of_artwork(&picture(1_560, 1_560)), (780, 780));
    }

    #[test]
    fn a_small_poster_keeps_its_size() {
        assert_eq!(size_of_artwork(&picture(200, 300)), (200, 300));
    }

    #[test]
    fn a_picture_that_is_too_big_or_damaged_is_refused() {
        assert!(artwork_of(&picture(4_001, 4_000)).is_err());
        assert!(artwork_of(&picture(200, 300)[..50]).is_err());
    }
}
