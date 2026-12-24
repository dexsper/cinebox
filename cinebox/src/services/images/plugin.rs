//! Pictures of plugin cards. Nobody checked the sites they come from, so they are decoded with limits.

mod artwork;

use std::io::Cursor;
use std::sync::Arc;

use cinebox_core::PosterSize;
use cinebox_plugins::{PluginId, Poster, Registry};
use egui::{Color32, ColorImage};
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder as _, ImageReader};
use thiserror::Error;
use tokio::sync::Semaphore;
use tokio::task::{JoinError, spawn_blocking};

use super::Outcome;
use super::failures::Failures;
use super::turns::Ticket;

/// Posters for print have fewer. A pixel takes up to 12 bytes on the way to the texture.
const MAX_SOURCE_PIXELS: u64 = 16_000_000;

/// Any GPU takes a texture with sides this long.
const MAX_SIDE: u32 = 2_048;

/// Each may hold a whole picture before it is scaled down.
const MAX_DECODERS: usize = 2;

/// A picture that is not loaded yet.
pub(super) struct Picture {
    pub(super) registry: Arc<Registry>,

    pub(super) plugin: PluginId,

    pub(super) poster: Poster,

    /// Those of [`decoders`], the same for all pictures.
    pub(super) decoders: Arc<Semaphore>,

    pub(super) failures: Arc<Failures>,
}

/// None of the texts holds the address, which may carry a token.
#[derive(Debug, Error)]
pub(crate) enum PictureError {
    #[error("cannot load it")]
    Load(#[from] cinebox_plugins::ImageError),

    #[error("cannot decode it")]
    Decode(#[from] image::ImageError),

    #[error("cannot write it as a file")]
    Encode(#[source] image::ImageError),

    #[error("{width}x{height} is too big")]
    TooBig { width: u32, height: u32 },

    #[error("it brought the decoder down")]
    Crash(#[from] JoinError),
}

/// Lets in as many decoders as may run at once.
pub(super) fn decoders() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(MAX_DECODERS))
}

impl Picture {
    /// For a tile among posters of `size`. The log hears why there is none: see [`Failures`].
    pub(super) async fn load_for_tile(self, size: PosterSize, ticket: Ticket) -> Outcome {
        let file = self.registry.image_in_turn(&self.plugin, &self.poster, ticket.turn()).await;

        match self.decoded(file, move |picture| Ok(to_texture(picture, size))).await {
            Ok(picture) => Outcome::Picture(picture),
            Err(PictureError::Load(cinebox_plugins::ImageError::Unwanted)) => Outcome::Unwanted,
            Err(error) => {
                self.failures.log(&self.plugin, &error);
                Outcome::Failure
            }
        }
    }

    /// As a JPEG file for the media session of the OS.
    pub(super) async fn load_as_artwork(self) -> Result<Arc<[u8]>, PictureError> {
        let file = self.registry.image(&self.plugin, &self.poster).await;
        let artwork = self.decoded(file, artwork::to_artwork).await?;

        Ok(artwork.into())
    }

    async fn decoded<T, F>(
        &self,
        file: Result<Vec<u8>, cinebox_plugins::ImageError>,
        convert: F,
    ) -> Result<T, PictureError>
    where
        T: Send + 'static,
        F: FnOnce(DynamicImage) -> Result<T, PictureError> + Send + 'static,
    {
        let bytes = file?;

        // Waiting fails only for a closed queue, and nothing closes this one.
        let _place = self.decoders.acquire().await;

        spawn_blocking(move || convert(decode(&bytes)?)).await?
    }
}

fn decode(bytes: &[u8]) -> Result<DynamicImage, PictureError> {
    let format = image::guess_format(bytes)?;
    let decoder = ImageReader::with_format(Cursor::new(bytes), format).into_decoder()?;
    let (width, height) = decoder.dimensions();

    if u64::from(width) * u64::from(height) > MAX_SOURCE_PIXELS {
        return Err(PictureError::TooBig { width, height });
    }

    Ok(DynamicImage::from_decoder(decoder)?)
}

fn to_texture(mut picture: DynamicImage, size: PosterSize) -> ColorImage {
    if picture.color().has_alpha() {
        // Transparent pixels have a color too, mostly black, which scaling would mix into the edge of a logo.
        picture = premultiplied(picture);
    }

    let (width, height) = (picture.width(), picture.height());
    let (kept_width, kept_height) = kept_size(width, height, size);
    if (kept_width, kept_height) != (width, height) {
        picture = picture.resize_exact(kept_width, kept_height, FilterType::Triangle);
    }

    let sides = [kept_width as usize, kept_height as usize];

    ColorImage::from_rgba_premultiplied(sides, &picture.into_rgba8())
}

fn premultiplied(picture: DynamicImage) -> DynamicImage {
    let mut picture = picture.into_rgba8();

    for pixel in picture.pixels_mut() {
        let [red, green, blue, alpha] = pixel.0;
        pixel.0 = Color32::from_rgba_unmultiplied(red, green, blue, alpha).to_array();
    }

    picture.into()
}

/// Whatever its proportions, a picture keeps no more pixels than a poster of TMDB of this size has.
fn kept_size(width: u32, height: u32, size: PosterSize) -> (u32, u32) {
    let poster_width = f64::from(size.width());
    let poster_pixels = poster_width * poster_width * 1.5;
    let pixels = f64::from(width) * f64::from(height);
    let longest_side = f64::from(width.max(height));

    let by_pixels = (poster_pixels / pixels).sqrt();
    let by_side = f64::from(MAX_SIDE) / longest_side;
    let scale = by_pixels.min(by_side).min(1.0);

    (scaled(width, scale), scaled(height, scale))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a side scaled down is no longer than it was"
)]
fn scaled(side: u32, scale: f64) -> u32 {
    let scaled = (f64::from(side) * scale).round() as u32;

    scaled.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, ImageFormat, Rgba, RgbaImage};

    pub(super) fn file(picture: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
        let mut file = Cursor::new(Vec::new());
        picture.into().write_to(&mut file, format).unwrap();

        file.into_inner()
    }

    fn texture_of(file: &[u8], size: PosterSize) -> ColorImage {
        to_texture(decode(file).unwrap(), size)
    }

    #[test]
    fn a_webp_picture_is_decoded() {
        let red = RgbaImage::from_pixel(3, 2, Rgba([255, 0, 0, 255]));

        let picture = texture_of(&file(red, ImageFormat::WebP), PosterSize::W342);

        assert_eq!(picture, ColorImage::filled([3, 2], Color32::RED));
    }

    #[test]
    fn a_huge_picture_is_refused_before_it_is_decoded() {
        let whole = file(GrayImage::new(5_000, 4_000), ImageFormat::Png);
        // Too little to decode, but its size is there.
        let start = &whole[..100];

        let error = decode(start).unwrap_err();

        assert!(matches!(error, PictureError::TooBig { width: 5_000, height: 4_000 }), "{error}");
    }

    #[test]
    fn a_broken_picture_is_an_error() {
        let whole = file(RgbaImage::new(200, 300), ImageFormat::Png);

        for broken in [&whole[..100], b"\xFF\xD8\xFF not a picture", b"<html>", b""] {
            let error = decode(broken).unwrap_err();

            assert!(matches!(error, PictureError::Decode(_)), "{error}");
        }
    }

    #[test]
    fn a_large_picture_is_scaled_down() {
        let large = GrayImage::new(1_600, 900);

        let picture = texture_of(&file(large, ImageFormat::Png), PosterSize::W342);

        // As many pixels as 342x513, as wide to high as it was.
        assert_eq!(picture.size, [558, 314]);
    }

    #[test]
    fn a_small_picture_is_not_scaled_up() {
        assert_eq!(kept_size(342, 513, PosterSize::W342), (342, 513));
        assert_eq!(kept_size(30, 20, PosterSize::W342), (30, 20));
    }

    #[test]
    fn a_strip_keeps_sides_that_a_texture_can_have() {
        assert_eq!(kept_size(16_000_000, 1, PosterSize::W780), (MAX_SIDE, 1));
        assert_eq!(kept_size(10, 40_000, PosterSize::W780), (1, MAX_SIDE));
    }

    #[test]
    fn a_logo_scaled_down_has_no_dark_edge() {
        let is_logo = |x: u32| x % 7 < 3;
        let logo = RgbaImage::from_fn(1_600, 900, |x, _| Rgba(if is_logo(x) { [255; 4] } else { [0; 4] }));

        let picture = texture_of(&file(logo, ImageFormat::Png), PosterSize::W342);

        // A white pixel that covers half of what is behind it is half white.
        let is_white = |pixel: &Color32| pixel.r().abs_diff(pixel.a()) <= 1;
        assert!(picture.pixels.iter().any(|pixel| (1..255).contains(&pixel.a())), "no pixel is on the edge");
        assert!(picture.pixels.iter().all(is_white));
    }
}
