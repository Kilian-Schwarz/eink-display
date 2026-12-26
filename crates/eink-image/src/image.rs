use crate::Error;

/// 8-bit grayscale image, sRGB encoded, row by row without padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrayImage {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Pixel data, `width * height` bytes.
    pub data: Vec<u8>,
}

/// 8-bit RGB image, sRGB encoded, row by row without padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbImage {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Pixel data, `width * height * 3` bytes.
    pub data: Vec<u8>,
}

macro_rules! common {
    ($t:ident, $channels:expr) => {
        impl $t {
            /// Wraps raw bytes. Fails if the size is zero or does not match.
            pub fn from_raw(width: usize, height: usize, data: Vec<u8>) -> Result<Self, Error> {
                let expected = width.checked_mul(height).and_then(|n| n.checked_mul($channels));
                if width == 0 || height == 0 || expected != Some(data.len()) {
                    return Err(Error::Size);
                }
                Ok(Self { width, height, data })
            }

            pub fn width(&self) -> usize {
                self.width
            }

            pub fn height(&self) -> usize {
                self.height
            }

            /// Copies a rectangle, e.g. the visible part of a "cover" fit.
            pub fn crop(&self, x: usize, y: usize, width: usize, height: usize) -> Result<Self, Error> {
                let fits = |start: usize, len: usize, max: usize| {
                    len > 0 && start.checked_add(len).is_some_and(|end| end <= max)
                };
                if !fits(x, width, self.width) || !fits(y, height, self.height) {
                    return Err(Error::Size);
                }
                let mut data = Vec::with_capacity(width * height * $channels);
                for row in self.data.chunks_exact(self.width * $channels).skip(y).take(height) {
                    data.extend_from_slice(&row[x * $channels..(x + width) * $channels]);
                }
                Ok(Self { width, height, data })
            }
        }
    };
}

common!(GrayImage, 1);
common!(RgbImage, 3);

/// Borrowed rectangle of an RGB image, so that a crop needs no copy.
#[derive(Clone, Copy, Debug)]
pub struct RgbView<'a> {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Bytes from one row to the next.
    pub(crate) stride: usize,
    /// Starts at the first pixel of the view.
    pub(crate) data: &'a [u8],
}

impl<'a> RgbView<'a> {
    /// Rectangle `x`, `y`, `width`, `height` in an image that is `full` pixels
    /// wide.
    pub fn new(data: &'a [u8], full: usize, rect: [usize; 4]) -> Result<Self, Error> {
        let [x, y, width, height] = rect;
        let stride = full.checked_mul(3).ok_or(Error::Size)?;
        let rows = y.checked_add(height).and_then(|n| n.checked_mul(stride));
        let fits = x.checked_add(width).is_some_and(|end| end <= full)
            && rows.is_some_and(|n| n <= data.len());
        if width == 0 || height == 0 || !fits {
            return Err(Error::Size);
        }
        Ok(RgbView { width, height, stride, data: &data[y * stride + x * 3..] })
    }

    pub(crate) fn row(&self, y: usize) -> &'a [u8] {
        &self.data[y * self.stride..][..self.width * 3]
    }
}

impl<'a> From<&'a RgbImage> for RgbView<'a> {
    fn from(i: &'a RgbImage) -> Self {
        RgbView { width: i.width, height: i.height, stride: i.width * 3, data: &i.data }
    }
}
