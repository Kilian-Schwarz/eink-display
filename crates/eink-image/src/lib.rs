//! Image pipeline for e-ink panels: makes photos look right with two levels,
//! four grays or six colors, and keeps text and lines sharp.
//!
//! 1. [`prepare_gray`] / [`prepare_rgb`] scale a photo and adapt its tones.
//! 2. The caller composes a canvas and a mask (photo or graphic per pixel).
//! 3. [`quantize_gray`] / [`quantize_rgb`] turn it into panel level indices.
//!
//! See the README for a complete example.

#![forbid(unsafe_code)]

mod image;
mod inks;
mod panel;
mod photo;
mod quantize;
mod resize;
mod tables;

pub use image::{GrayImage, RgbImage, RgbView};
pub use panel::Panel;
pub use photo::{prepare_gray, prepare_rgb, resize, Adjust};
pub use quantize::{quantize_gray, quantize_rgb, Dither, Indexed, GRAPHIC, PATTERN};

/// Invalid input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A size is zero or too large, or buffer length and size do not match.
    Size,
    /// Unusable panel levels, or a color panel where a gray one is needed.
    Panel,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Size => "image size does not match",
            Error::Panel => "panel levels are not usable",
        })
    }
}

impl std::error::Error for Error {}

/// Compiles and runs the README example with the tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
