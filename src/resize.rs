use crate::error::{Error, Result};

const COEF_BITS: i32 = 11;
const COEF_SCALE: f32 = (1 << COEF_BITS) as f32;

/// Bilinear resize for packed BGR8 images.
///
/// Pixel-center mapping follows the `(dst + 0.5) * scale - 0.5` convention and
/// uses 11-bit fixed-point interpolation coefficients, matching the usual
/// OpenCV `INTER_LINEAR` 8-bit path without linking OpenCV.
pub fn resize_bgr(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Result<Vec<u8>> {
    validate_bgr(src, src_w, src_h)?;
    if dst_w == 0 || dst_h == 0 {
        return Err(Error::Image(
            "resize target width and height must be greater than zero".to_string(),
        ));
    }
    if src_w == dst_w && src_h == dst_h {
        return Ok(src.to_vec());
    }
    if src_w == dst_w.saturating_mul(2) && src_h == dst_h.saturating_mul(2) {
        return Ok(resize_area_2x2(src, src_w, dst_w, dst_h));
    }

    let (xofs, ialpha) = axis_coefficients(src_w, dst_w, true);
    let (yofs, ibeta) = axis_coefficients(src_h, dst_h, false);
    let mut out = vec![0_u8; dst_w * dst_h * 3];
    let row_stride = dst_w * 3;
    let mut row0 = vec![0_i32; row_stride];
    let mut row1 = vec![0_i32; row_stride];

    for dy in 0..dst_h {
        let sy0 = clip_i32(yofs[dy], 0, src_h as i32) as usize;
        let sy1 = clip_i32(yofs[dy] + 1, 0, src_h as i32) as usize;
        resize_horizontal(
            &src[sy0 * src_w * 3..(sy0 + 1) * src_w * 3],
            src_w,
            &xofs,
            &ialpha,
            &mut row0,
        );
        resize_horizontal(
            &src[sy1 * src_w * 3..(sy1 + 1) * src_w * 3],
            src_w,
            &xofs,
            &ialpha,
            &mut row1,
        );

        let b0 = i32::from(ibeta[dy * 2]);
        let b1 = i32::from(ibeta[dy * 2 + 1]);
        let dst_row = &mut out[dy * row_stride..(dy + 1) * row_stride];
        for x in 0..row_stride {
            let value = (((b0 * (row0[x] >> 4)) >> 16) + ((b1 * (row1[x] >> 4)) >> 16) + 2) >> 2;
            dst_row[x] = value.clamp(0, 255) as u8;
        }
    }

    Ok(out)
}

/// Compute source indices and 11-bit weights for one axis.
fn axis_coefficients(src: usize, dst: usize, clamp_edges: bool) -> (Vec<i32>, Vec<i16>) {
    let scale = src as f64 / dst as f64;
    let mut offsets = vec![0_i32; dst];
    let mut weights = vec![0_i16; dst * 2];
    for d in 0..dst {
        let mut fx = ((d as f64 + 0.5) * scale - 0.5) as f32;
        let mut offset = fx.floor() as i32;
        fx -= offset as f32;
        if clamp_edges {
            if offset < 0 {
                fx = 0.0;
                offset = 0;
            }
            let max = src as i32 - 1;
            if offset >= max {
                fx = 0.0;
                offset = max;
            }
        }
        offsets[d] = offset;
        weights[d * 2] = round_coefficient((1.0 - fx) * COEF_SCALE);
        weights[d * 2 + 1] = round_coefficient(fx * COEF_SCALE);
    }
    (offsets, weights)
}

fn round_coefficient(value: f32) -> i16 {
    (value.round_ties_even() as i32).clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

fn resize_horizontal(
    src_row: &[u8],
    src_w: usize,
    offsets: &[i32],
    weights: &[i16],
    dst_row: &mut [i32],
) {
    let max_x = src_w.saturating_sub(1);
    for dx in 0..offsets.len() {
        let sx = offsets[dx].clamp(0, max_x as i32) as usize;
        let sx1 = (sx + 1).min(max_x);
        let a0 = i32::from(weights[dx * 2]);
        let a1 = i32::from(weights[dx * 2 + 1]);
        let src0 = sx * 3;
        let src1 = sx1 * 3;
        let dst = dx * 3;
        dst_row[dst] = i32::from(src_row[src0]) * a0 + i32::from(src_row[src1]) * a1;
        dst_row[dst + 1] = i32::from(src_row[src0 + 1]) * a0 + i32::from(src_row[src1 + 1]) * a1;
        dst_row[dst + 2] = i32::from(src_row[src0 + 2]) * a0 + i32::from(src_row[src1 + 2]) * a1;
    }
}

fn clip_i32(value: i32, low: i32, high_exclusive: i32) -> i32 {
    if value < low {
        low
    } else if value >= high_exclusive {
        high_exclusive - 1
    } else {
        value
    }
}

fn resize_area_2x2(src: &[u8], src_w: usize, dst_w: usize, dst_h: usize) -> Vec<u8> {
    let mut out = vec![0_u8; dst_w * dst_h * 3];
    let src_stride = src_w * 3;
    let dst_stride = dst_w * 3;
    for dy in 0..dst_h {
        let row0 = dy * 2 * src_stride;
        let row1 = row0 + src_stride;
        let dst_row = dy * dst_stride;
        for dx in 0..dst_w {
            let x0 = dx * 2 * 3;
            let dst_x = dx * 3;
            for c in 0..3 {
                let sum = u16::from(src[row0 + x0 + c])
                    + u16::from(src[row0 + x0 + 3 + c])
                    + u16::from(src[row1 + x0 + c])
                    + u16::from(src[row1 + x0 + 3 + c]);
                out[dst_row + dst_x + c] = ((sum + 2) >> 2) as u8;
            }
        }
    }
    out
}

/// Convert packed BGR8 pixels into a normalized CHW float buffer.
///
/// The destination can be either a single image (`base = 0`) or one slice of a
/// batch tensor. `base` is the float offset of the sample, `plane_stride` is the
/// number of floats between channel planes, and `row_stride` is the width of
/// the destination plane.
#[allow(clippy::too_many_arguments)]
pub fn normalize_bgr_into(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    mean: [f32; 3],
    std: [f32; 3],
    dst: &mut [f32],
    base: usize,
    plane_stride: usize,
    row_stride: usize,
) -> Result<()> {
    validate_bgr(src, src_w, src_h)?;
    if std.contains(&0.0) {
        return Err(Error::Config(
            "normalization std values must be non-zero".to_string(),
        ));
    }
    if row_stride < src_w {
        return Err(Error::Config(
            "normalization row stride is smaller than source width".to_string(),
        ));
    }
    let required = base
        .checked_add(plane_stride.saturating_mul(2))
        .and_then(|v| v.checked_add((src_h.saturating_sub(1)).saturating_mul(row_stride)))
        .and_then(|v| v.checked_add(src_w))
        .ok_or_else(|| Error::Image("normalized buffer size overflow".to_string()))?;
    if dst.len() < required {
        return Err(Error::Image(format!(
            "normalized buffer too small: need at least {required} floats, got {}",
            dst.len()
        )));
    }

    let mul = [
        (1.0 / 255.0) / std[0],
        (1.0 / 255.0) / std[1],
        (1.0 / 255.0) / std[2],
    ];
    let add = [-mean[0] / std[0], -mean[1] / std[1], -mean[2] / std[2]];

    for y in 0..src_h {
        let src_row = &src[y * src_w * 3..(y + 1) * src_w * 3];
        let row_off = y * row_stride;
        for x in 0..src_w {
            let px = x * 3;
            let off = base + row_off + x;
            let b = src_row[px] as f32;
            let g = src_row[px + 1] as f32;
            let r = src_row[px + 2] as f32;
            dst[off] = b * mul[0] + add[0];
            dst[off + plane_stride] = g * mul[1] + add[1];
            dst[off + plane_stride * 2] = r * mul[2] + add[2];
        }
    }

    Ok(())
}

pub(crate) fn validate_bgr(src: &[u8], width: usize, height: usize) -> Result<()> {
    let expected = width
        .checked_mul(height)
        .and_then(|v| v.checked_mul(3))
        .ok_or_else(|| Error::Image("image dimensions overflow".to_string()))?;
    if width == 0 || height == 0 {
        return Err(Error::Image(
            "image width and height must be greater than zero".to_string(),
        ));
    }
    if src.len() != expected {
        return Err(Error::Image(format!(
            "BGR buffer size mismatch: expected {expected}, got {}",
            src.len()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::resize_bgr;

    #[test]
    fn identity_resize_copies_input() {
        let src = vec![1, 2, 3, 4, 5, 6];
        assert_eq!(resize_bgr(&src, 2, 1, 2, 1).unwrap(), src);
    }

    #[test]
    fn two_by_two_upscale_preserves_channel_order() {
        // One black pixel, one white pixel.
        let src = vec![0, 10, 20, 30, 40, 50];
        let out = resize_bgr(&src, 2, 1, 4, 1).unwrap();
        // Output endpoints are exact source pixels.
        assert_eq!(&out[..3], &[0, 10, 20]);
        assert_eq!(&out[9..12], &[30, 40, 50]);
    }

    #[test]
    fn rejects_bad_source_len() {
        assert!(resize_bgr(&[0; 5], 2, 1, 2, 1).is_err());
    }
}
