use std::{fmt, io::Cursor};

use exif::{In, Reader as ExifReader, Tag};
use image::{DynamicImage, ImageReader};

use crate::error::{Error, Result};
use crate::resize::{normalize_bgr_into, resize_bgr, validate_bgr};

/// Safety limits applied before decoding an untrusted image.
const MAX_DECODE_PIXELS: u64 = 32_000_000;
const MAX_DECODE_SIDE: u32 = 30_000;

/// Packed BGR8 image, the internal format used by the OCR models.
#[derive(Clone)]
pub struct BgrImage {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

impl fmt::Debug for BgrImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BgrImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.data.len())
            .finish()
    }
}

impl BgrImage {
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Result<Self> {
        validate_bgr(&data, width, height)?;
        Ok(Self {
            width,
            height,
            data,
        })
    }

    /// Decode PNG/JPEG/WebP/BMP/TIFF/GIF bytes and apply EXIF orientation.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.is_empty() {
            return Err(Error::Image("image payload is empty".to_string()));
        }

        let reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| Error::Image(format!("failed to detect image format: {e}")))?;
        let format = reader
            .format()
            .ok_or_else(|| Error::Image("unrecognized image format".to_string()))?;
        let (width, height) = reader
            .into_dimensions()
            .map_err(|e| Error::Image(format!("failed to read image dimensions: {e}")))?;
        if width == 0 || height == 0 {
            return Err(Error::Image(
                "image width and height must be greater than zero".to_string(),
            ));
        }
        let pixels = u64::from(width) * u64::from(height);
        if pixels > MAX_DECODE_PIXELS || width > MAX_DECODE_SIDE || height > MAX_DECODE_SIDE {
            return Err(Error::ImageTooLarge(format!(
                "decoded image is {width}x{height}; limits are {MAX_DECODE_SIDE}px per side and {MAX_DECODE_PIXELS} pixels"
            )));
        }

        let dynamic = image::load_from_memory_with_format(bytes, format)
            .map_err(|e| Error::Image(format!("failed to decode image: {e}")))?;
        let orientation = exif_orientation(bytes);
        let dynamic = apply_exif_orientation(dynamic, orientation);
        dynamic_to_bgr(dynamic)
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn into_data(self) -> Vec<u8> {
        self.data
    }

    pub fn resize(&self, width: usize, height: usize) -> Result<Self> {
        let data = resize_bgr(&self.data, self.width, self.height, width, height)?;
        Self::new(width, height, data)
    }

    /// Resize and convert directly to a normalized CHW float buffer.
    pub fn resize_normalized(
        &self,
        width: usize,
        height: usize,
        mean: [f32; 3],
        std: [f32; 3],
    ) -> Result<Vec<f32>> {
        let resized = self.resize(width, height)?;
        let plane = width
            .checked_mul(height)
            .ok_or_else(|| Error::Image("normalized plane size overflow".to_string()))?;
        let mut out = vec![
            0.0_f32;
            3usize.checked_mul(plane).ok_or_else(|| Error::Image(
                "normalized buffer size overflow".to_string()
            ))?
        ];
        normalize_bgr_into(
            resized.data(),
            width,
            height,
            mean,
            std,
            &mut out,
            0,
            plane,
            width,
        )?;
        Ok(out)
    }

    /// Add black padding above and below the image.
    pub fn pad_vertical(&self, top: usize, bottom: usize) -> Result<Self> {
        if top == 0 && bottom == 0 {
            return Ok(self.clone());
        }
        let new_height = self
            .height
            .checked_add(top)
            .and_then(|v| v.checked_add(bottom))
            .ok_or_else(|| Error::Image("padded image height overflow".to_string()))?;
        let mut data = vec![0_u8; self.width * new_height * 3];
        let row_bytes = self.width * 3;
        let offset = top * row_bytes;
        data[offset..offset + self.height * row_bytes].copy_from_slice(&self.data);
        Self::new(self.width, new_height, data)
    }

    pub fn crop_rect(&self, x: usize, y: usize, width: usize, height: usize) -> Result<Self> {
        let x_end = x
            .checked_add(width)
            .ok_or_else(|| Error::Image("crop x range overflow".to_string()))?;
        let y_end = y
            .checked_add(height)
            .ok_or_else(|| Error::Image("crop y range overflow".to_string()))?;
        if width == 0 || height == 0 || x_end > self.width || y_end > self.height {
            return Err(Error::Image(format!(
                "crop rectangle x={x} y={y} width={width} height={height} is outside {}x{}",
                self.width, self.height
            )));
        }
        let mut data = vec![0_u8; width * height * 3];
        let row_bytes = width * 3;
        for row in 0..height {
            let src = ((y + row) * self.width + x) * 3;
            let dst = row * row_bytes;
            data[dst..dst + row_bytes].copy_from_slice(&self.data[src..src + row_bytes]);
        }
        Self::new(width, height, data)
    }

    /// Crop a quadrilateral into an upright rectangle. Tilted quads are
    /// perspective-rectified; tall crops are rotated counter-clockwise 90°.
    ///
    /// `quad` must be ordered top-left, top-right, bottom-right, bottom-left and
    /// coordinates refer to this image.
    pub fn crop_quad(&self, quad: &[[f32; 2]; 4]) -> Result<Self> {
        let width = distance(quad[0], quad[1]).max(distance(quad[2], quad[3])) as usize;
        let height = distance(quad[0], quad[3]).max(distance(quad[1], quad[2])) as usize;
        let width = width.max(1);
        let height = height.max(1);

        let homography = unit_square_to_quad(quad).ok_or_else(|| {
            Error::Decode("degenerate text box: cannot compute perspective transform".to_string())
        })?;
        let mut out = vec![0_u8; width * height * 3];
        let src_w = self.width;
        let src_h = self.height;
        let max_x = src_w.saturating_sub(1) as f64;
        let max_y = src_h.saturating_sub(1) as f64;

        for y in 0..height {
            let t = y as f64 / height as f64;
            for x in 0..width {
                let s = x as f64 / width as f64;
                let denom = homography[6] * s + homography[7] * t + 1.0;
                if denom.abs() < 1e-12 {
                    continue;
                }
                let u = ((homography[0] * s + homography[1] * t + homography[2]) / denom)
                    .clamp(0.0, max_x);
                let v = ((homography[3] * s + homography[4] * t + homography[5]) / denom)
                    .clamp(0.0, max_y);
                let dst = (y * width + x) * 3;
                let x_base = u.floor() as isize;
                let y_base = v.floor() as isize;
                let fx = (u - u.floor()) as f32;
                let fy = (v - v.floor()) as f32;
                let wx = [
                    cubic_weight(1.0 + fx),
                    cubic_weight(fx),
                    cubic_weight(1.0 - fx),
                    cubic_weight(2.0 - fx),
                ];
                let wy = [
                    cubic_weight(1.0 + fy),
                    cubic_weight(fy),
                    cubic_weight(1.0 - fy),
                    cubic_weight(2.0 - fy),
                ];
                let mut accum = [0.0_f32; 3];
                for (row_offset, wy_value) in wy.iter().enumerate() {
                    let sy =
                        (y_base + row_offset as isize - 1).clamp(0, src_h as isize - 1) as usize;
                    for (col_offset, wx_value) in wx.iter().enumerate() {
                        let sx = (x_base + col_offset as isize - 1).clamp(0, src_w as isize - 1)
                            as usize;
                        let weight = wy_value * wx_value;
                        let index = (sy * src_w + sx) * 3;
                        for c in 0..3 {
                            accum[c] += self.data[index + c] as f32 * weight;
                        }
                    }
                }
                for c in 0..3 {
                    out[dst + c] = accum[c].round_ties_even().clamp(0.0, 255.0) as u8;
                }
            }
        }

        let image = Self::new(width, height, out)?;
        if height as f64 / width as f64 >= 1.5 {
            Ok(image.rotate_90_ccw())
        } else {
            Ok(image)
        }
    }

    pub fn rotate_180(&self) -> Self {
        let pixel_count = self.width * self.height;
        let mut data = vec![0_u8; self.data.len()];
        for i in 0..pixel_count {
            let src = i * 3;
            let dst = (pixel_count - 1 - i) * 3;
            data[dst..dst + 3].copy_from_slice(&self.data[src..src + 3]);
        }
        Self {
            width: self.width,
            height: self.height,
            data,
        }
    }

    /// Rotate 90° counter-clockwise, matching `numpy.rot90`.
    pub fn rotate_90_ccw(&self) -> Self {
        let new_width = self.height;
        let new_height = self.width;
        let mut data = vec![0_u8; self.data.len()];
        for y in 0..self.height {
            for x in 0..self.width {
                let src = (y * self.width + x) * 3;
                // numpy.rot90: new[i, j] = old[j, width - 1 - i].
                let nx = y;
                let ny = self.width - 1 - x;
                let dst = (ny * new_width + nx) * 3;
                data[dst..dst + 3].copy_from_slice(&self.data[src..src + 3]);
            }
        }
        Self {
            width: new_width,
            height: new_height,
            data,
        }
    }
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}

/// Cubic convolution kernel used by OpenCV's 8-bit bicubic sampling.
#[inline]
fn cubic_weight(x: f32) -> f32 {
    const A: f32 = -0.75;
    let x = x.abs();
    if x <= 1.0 {
        ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0
    } else if x < 2.0 {
        ((A * x - 5.0 * A) * x + 8.0 * A) * x - 4.0 * A
    } else {
        0.0
    }
}

fn dynamic_to_bgr(image: DynamicImage) -> Result<BgrImage> {
    match image {
        DynamicImage::ImageRgb8(rgb) => {
            let (w, h) = (rgb.width() as usize, rgb.height() as usize);
            let data = rgb_to_bgr(rgb.as_raw());
            BgrImage::new(w, h, data)
        }
        DynamicImage::ImageRgba8(rgba) => {
            let (w, h) = (rgba.width() as usize, rgba.height() as usize);
            let data = rgba_to_bgr(rgba.as_raw());
            BgrImage::new(w, h, data)
        }
        DynamicImage::ImageLuma8(gray) => {
            let (w, h) = (gray.width() as usize, gray.height() as usize);
            let mut data = vec![0_u8; w * h * 3];
            for (src, dst) in gray.as_raw().iter().zip(data.as_chunks_mut::<3>().0) {
                dst[0] = *src;
                dst[1] = *src;
                dst[2] = *src;
            }
            BgrImage::new(w, h, data)
        }
        DynamicImage::ImageLumaA8(gray_alpha) => {
            let (w, h) = (gray_alpha.width() as usize, gray_alpha.height() as usize);
            let mut data = vec![0_u8; w * h * 3];
            for (src, dst) in gray_alpha
                .as_raw()
                .as_chunks::<2>()
                .0
                .iter()
                .zip(data.as_chunks_mut::<3>().0)
            {
                let gray = u32::from(src[0]);
                let alpha = u32::from(src[1]);
                let value = ((gray * alpha + 255 * (255 - alpha)) / 255).min(255) as u8;
                dst[0] = value;
                dst[1] = value;
                dst[2] = value;
            }
            BgrImage::new(w, h, data)
        }
        other => {
            let rgba = other.to_rgba8();
            let (w, h) = (rgba.width() as usize, rgba.height() as usize);
            let data = rgba_to_bgr(rgba.as_raw());
            BgrImage::new(w, h, data)
        }
    }
}

fn rgb_to_bgr(rgb: &[u8]) -> Vec<u8> {
    let mut out = vec![0_u8; rgb.len()];
    for (src, dst) in rgb
        .as_chunks::<3>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<3>().0)
    {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
    }
    out
}

/// Composite RGBA over a contrasting background, then convert to BGR.
fn rgba_to_bgr(rgba: &[u8]) -> Vec<u8> {
    let mut max_alpha = 0_u8;
    for px in rgba.as_chunks::<4>().0 {
        max_alpha = max_alpha.max(px[3]);
    }

    let background = if max_alpha == 0 {
        [255_u8, 255, 255]
    } else {
        let mut sum = 0.0_f64;
        let mut count = 0_u64;
        for px in rgba.as_chunks::<4>().0 {
            if px[3] != max_alpha {
                continue;
            }
            let r = f64::from(px[0]);
            let g = f64::from(px[1]);
            let b = f64::from(px[2]);
            sum += 0.299 * r + 0.587 * g + 0.114 * b;
            count += 1;
        }
        if count != 0 && sum / (count as f64) < 128.0 {
            [255, 255, 255]
        } else {
            [0, 0, 0]
        }
    };

    let mut out = vec![0_u8; rgba.len() / 4 * 3];
    for (src, dst) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<3>().0)
    {
        let alpha = u32::from(src[3]);
        let inv = 255 - alpha;
        let r = ((u32::from(src[0]) * alpha) / 255) + ((u32::from(background[0]) * inv) / 255);
        let g = ((u32::from(src[1]) * alpha) / 255) + ((u32::from(background[1]) * inv) / 255);
        let b = ((u32::from(src[2]) * alpha) / 255) + ((u32::from(background[2]) * inv) / 255);
        dst[0] = b.min(255) as u8;
        dst[1] = g.min(255) as u8;
        dst[2] = r.min(255) as u8;
    }
    out
}

fn exif_orientation(bytes: &[u8]) -> Option<u32> {
    let mut cursor = Cursor::new(bytes);
    let exif = ExifReader::new().read_from_container(&mut cursor).ok()?;
    let field = exif.get_field(Tag::Orientation, In::PRIMARY)?;
    field.value.get_uint(0)
}

fn apply_exif_orientation(image: DynamicImage, orientation: Option<u32>) -> DynamicImage {
    match orientation.unwrap_or(1) {
        2 => image.fliph(),
        3 => image.rotate180(),
        4 => image.flipv(),
        5 => image.fliph().rotate90(),
        6 => image.rotate90(),
        7 => image.fliph().rotate270(),
        8 => image.rotate270(),
        _ => image,
    }
}

/// Homography from (s,t) in the unit square to the destination quad.
/// Corners map (0,0)->p0, (1,0)->p1, (1,1)->p2, (0,1)->p3.
fn unit_square_to_quad(quad: &[[f32; 2]; 4]) -> Option<[f64; 8]> {
    let corners = [
        (0.0_f64, 0.0_f64, quad[0]),
        (1.0, 0.0, quad[1]),
        (1.0, 1.0, quad[2]),
        (0.0, 1.0, quad[3]),
    ];
    let mut matrix = [[0.0_f64; 9]; 8];
    for (index, (s, t, p)) in corners.iter().enumerate() {
        let x = f64::from(p[0]);
        let y = f64::from(p[1]);
        matrix[index * 2] = [*s, *t, 1.0, 0.0, 0.0, 0.0, -s * x, -t * x, x];
        matrix[index * 2 + 1] = [0.0, 0.0, 0.0, *s, *t, 1.0, -s * y, -t * y, y];
    }
    solve_linear_8(matrix)
}

fn solve_linear_8(mut matrix: [[f64; 9]; 8]) -> Option<[f64; 8]> {
    for col in 0..8 {
        let mut pivot = col;
        let mut pivot_abs = matrix[col][col].abs();
        for (row, values) in matrix.iter().enumerate().skip(col + 1) {
            let value = values[col].abs();
            if value > pivot_abs {
                pivot_abs = value;
                pivot = row;
            }
        }
        if pivot_abs < 1e-12 {
            return None;
        }
        if pivot != col {
            matrix.swap(pivot, col);
        }
        let divisor = matrix[col][col];
        for value in &mut matrix[col][col..] {
            *value /= divisor;
        }
        let pivot_row = matrix[col];
        for (row_index, row) in matrix.iter_mut().enumerate() {
            if row_index == col {
                continue;
            }
            let factor = row[col];
            if factor == 0.0 {
                continue;
            }
            for (k, value) in row.iter_mut().enumerate().skip(col) {
                *value -= factor * pivot_row[k];
            }
        }
    }
    let mut out = [0.0_f64; 8];
    for (i, value) in out.iter_mut().enumerate() {
        *value = matrix[i][8];
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{BgrImage, unit_square_to_quad};

    #[test]
    fn homography_maps_unit_corners_to_quad() {
        let quad = [[10.0, 20.0], [110.0, 30.0], [100.0, 80.0], [0.0, 70.0]];
        let h = unit_square_to_quad(&quad).expect("homography");
        for (s, t, expected) in [
            (0.0, 0.0, quad[0]),
            (1.0, 0.0, quad[1]),
            (1.0, 1.0, quad[2]),
            (0.0, 1.0, quad[3]),
        ] {
            let denom = h[6] * s + h[7] * t + 1.0;
            let x = (h[0] * s + h[1] * t + h[2]) / denom;
            let y = (h[3] * s + h[4] * t + h[5]) / denom;
            assert!((x - f64::from(expected[0])).abs() < 1e-6);
            assert!((y - f64::from(expected[1])).abs() < 1e-6);
        }
    }

    #[test]
    fn crop_quad_rectifies_axis_aligned_patch() {
        // 4x2 image, one pixel is marked per column for easy verification.
        let data = vec![
            1, 2, 3, 10, 20, 30, 100, 110, 120, 200, 210, 220, // y=0
            4, 5, 6, 40, 50, 60, 130, 140, 150, 230, 240, 250, // y=1
        ];
        let image = BgrImage::new(4, 2, data).unwrap();
        let quad = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let crop = image.crop_quad(&quad).unwrap();
        assert_eq!((crop.width(), crop.height()), (2, 2));
        assert_eq!(&crop.data()[..3], &[1, 2, 3]);
    }

    #[test]
    fn tall_crop_is_rotated_ccw() {
        let image = BgrImage::new(1, 3, vec![1, 1, 1, 2, 2, 2, 3, 3, 3]).unwrap();
        let quad = [[0.0, 0.0], [1.0, 0.0], [1.0, 3.0], [0.0, 3.0]];
        let crop = image.crop_quad(&quad).unwrap();
        assert_eq!((crop.width(), crop.height()), (3, 1));
        // rot90 CCW of [1,2,3] (top to bottom) is [1,2,3] (left to right).
        assert_eq!(crop.data(), &[1, 1, 1, 2, 2, 2, 3, 3, 3]);
    }

    #[test]
    fn rotate_180_reverses_pixels() {
        let image = BgrImage::new(2, 1, vec![1, 1, 1, 2, 2, 2]).unwrap();
        let rotated = image.rotate_180();
        assert_eq!(rotated.data(), &[2, 2, 2, 1, 1, 1]);
    }
}
