use std::{path::Path, time::Instant};

use ort::{inputs, session::Session, value::Tensor};

use crate::{
    config::{DetConfig, LimitType, RuntimeConfig},
    error::{Error, Result},
    image::BgrImage,
    model::{ModelKind, open_session},
    types::Quad,
};

const MAX_DET_INPUT_PIXELS: usize = 16_000_000;

#[derive(Debug)]
pub struct DetOutput {
    pub boxes: Vec<Quad>,
    pub elapsed_ms: f64,
}

pub struct Detector {
    session: Session,
    input_name: String,
    config: DetConfig,
}

impl Detector {
    pub fn new(model: &Path, config: DetConfig, runtime: &RuntimeConfig) -> Result<Self> {
        let session = open_session(model, runtime, ModelKind::Det)?;
        let input_name = session.inputs()[0].name().to_string();
        Ok(Self {
            session,
            input_name,
            config,
        })
    }

    /// Run detection on `image`. Returned boxes are in `image` coordinates.
    pub fn detect(
        &mut self,
        image: &BgrImage,
        box_thresh: f32,
        unclip_ratio: f32,
    ) -> Result<DetOutput> {
        let start = Instant::now();
        let (input_w, input_h) = det_input_dims(
            image.width(),
            image.height(),
            self.config.limit_side_len,
            self.config.limit_type,
        )?;
        let input_pixels = input_w
            .checked_mul(input_h)
            .ok_or_else(|| Error::ImageTooLarge("detector input size overflow".to_string()))?;
        if input_pixels > MAX_DET_INPUT_PIXELS {
            return Err(Error::ImageTooLarge(format!(
                "detector input would be {input_w}x{input_h} ({input_pixels} pixels), above the {MAX_DET_INPUT_PIXELS}-pixel safety limit"
            )));
        }
        let data = image.resize_normalized(input_w, input_h, self.config.mean, self.config.std)?;
        let tensor = Tensor::<f32>::from_array(([1_usize, 3, input_h, input_w], data))?;
        let outputs = self
            .session
            .run(inputs![self.input_name.as_str() => tensor])?;
        let (shape, prediction) = outputs[0].try_extract_tensor::<f32>()?;
        if shape.len() != 4 || shape[0] != 1 || shape[1] != 1 {
            return Err(Error::Decode(format!(
                "unexpected detection output shape {shape:?}; expected [1, 1, H, W]"
            )));
        }
        let pred_h = usize::try_from(shape[2])
            .map_err(|_| Error::Decode("negative detection height".to_string()))?;
        let pred_w = usize::try_from(shape[3])
            .map_err(|_| Error::Decode("negative detection width".to_string()))?;
        let (boxes, _scores) = postprocess(
            prediction,
            pred_w,
            pred_h,
            image.width(),
            image.height(),
            &self.config,
            box_thresh,
            unclip_ratio,
        )?;
        Ok(DetOutput {
            boxes,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }
}

fn det_input_dims(
    width: usize,
    height: usize,
    limit_side_len: usize,
    limit_type: LimitType,
) -> Result<(usize, usize)> {
    let min_side = width.min(height) as f64;
    let max_side = width.max(height) as f64;
    let ratio = match limit_type {
        LimitType::Min => {
            if min_side < limit_side_len as f64 {
                limit_side_len as f64 / min_side
            } else {
                1.0
            }
        }
        LimitType::Max => {
            if max_side > limit_side_len as f64 {
                limit_side_len as f64 / max_side
            } else {
                1.0
            }
        }
    };
    let mut resize_h = (height as f64 * ratio).floor() as usize;
    let mut resize_w = (width as f64 * ratio).floor() as usize;
    resize_h = round_to_multiple_of_32(resize_h);
    resize_w = round_to_multiple_of_32(resize_w);
    if resize_h == 0 || resize_w == 0 {
        return Err(Error::Image(
            "detector resize produced a zero dimension".to_string(),
        ));
    }
    Ok((resize_w, resize_h))
}

fn round_to_multiple_of_32(value: usize) -> usize {
    let rounded = (value as f64 / 32.0).round_ties_even() as usize * 32;
    rounded.max(32)
}

struct MinAreaRect {
    corners: Quad,
    width: f32,
    height: f32,
}

#[derive(Clone, Copy)]
struct RectFit {
    area: f64,
    ux: f64,
    uy: f64,
    vx: f64,
    vy: f64,
    min_u: f64,
    max_u: f64,
    min_v: f64,
    max_v: f64,
}

#[allow(clippy::too_many_arguments)]
fn postprocess(
    pred: &[f32],
    pred_w: usize,
    pred_h: usize,
    dest_w: usize,
    dest_h: usize,
    cfg: &DetConfig,
    box_thresh: f32,
    unclip_ratio: f32,
) -> Result<(Vec<Quad>, Vec<f32>)> {
    if pred_w == 0 || pred_h == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let expected = pred_w
        .checked_mul(pred_h)
        .ok_or_else(|| Error::Decode("detection map size overflow".to_string()))?;
    if pred.len() < expected {
        return Err(Error::Decode(format!(
            "detection map is truncated: expected {expected}, got {}",
            pred.len()
        )));
    }

    let mut mask = vec![0_u8; expected];
    for (dst, value) in mask.iter_mut().zip(pred.iter()) {
        if *value > cfg.thresh {
            *dst = 1;
        }
    }
    if cfg.use_dilation {
        mask = dilate_2x2(&mask, pred_w, pred_h);
    }
    let components = connected_components(&mut mask, pred_w, pred_h, cfg.max_candidates);

    let mut boxes = Vec::new();
    let mut scores = Vec::new();
    for component in components {
        if component.len() < 3 {
            continue;
        }
        let Some(rect) = min_area_rect(&component) else {
            continue;
        };
        let min_side = rect.width.min(rect.height);
        if min_side < cfg.min_size as f32 {
            continue;
        }
        let score = box_score_fast(pred, pred_w, pred_h, &rect.corners);
        if score < box_thresh {
            continue;
        }

        let area = f64::from(rect.width) * f64::from(rect.height);
        let perimeter = 2.0 * (f64::from(rect.width) + f64::from(rect.height));
        if perimeter <= 0.0 {
            continue;
        }
        let distance = area * f64::from(unclip_ratio) / perimeter;
        if !distance.is_finite() || distance < 0.0 {
            continue;
        }
        let expanded = expand_corners(&rect.corners, distance);
        let expanded_min_side =
            (rect.width + 2.0 * distance as f32).min(rect.height + 2.0 * distance as f32);
        if expanded_min_side < cfg.min_size as f32 + 2.0 {
            continue;
        }

        let mut scaled = expanded;
        scale_to_dest(&mut scaled, pred_w, pred_h, dest_w, dest_h);
        let mut box_ = order_points_clockwise(scaled);
        clip_to_image(&mut box_, dest_w, dest_h);
        if l2(box_[0], box_[1]) as i32 <= 3 || l2(box_[0], box_[3]) as i32 <= 3 {
            continue;
        }
        boxes.push(box_);
        scores.push(score);
    }

    sort_boxes(&mut boxes, &mut scores);
    Ok((boxes, scores))
}

fn dilate_2x2(mask: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut out = vec![0_u8; mask.len()];
    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let mut value = mask[row + x];
            if x > 0 {
                value |= mask[row + x - 1];
            }
            if y > 0 {
                let prev = row - width;
                value |= mask[prev + x];
                if x > 0 {
                    value |= mask[prev + x - 1];
                }
            }
            out[row + x] = value;
        }
    }
    out
}

fn connected_components(
    mask: &mut [u8],
    width: usize,
    height: usize,
    max_components: usize,
) -> Vec<Vec<[i32; 2]>> {
    let mut components = Vec::new();
    if max_components == 0 {
        return components;
    }
    let mut stack: Vec<(i32, i32)> = Vec::new();
    'scan: for y in 0..height {
        for x in 0..width {
            let start = y * width + x;
            if mask[start] == 0 {
                continue;
            }
            mask[start] = 0;
            stack.push((x as i32, y as i32));
            let mut points = Vec::new();
            while let Some((cx, cy)) = stack.pop() {
                points.push([cx, cy]);
                for dy in -1_i32..=1 {
                    let ny = cy + dy;
                    if ny < 0 || ny >= height as i32 {
                        continue;
                    }
                    for dx in -1_i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = cx + dx;
                        if nx < 0 || nx >= width as i32 {
                            continue;
                        }
                        let idx = ny as usize * width + nx as usize;
                        if mask[idx] != 0 {
                            mask[idx] = 0;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            components.push(points);
            if components.len() >= max_components {
                break 'scan;
            }
        }
    }
    components
}

fn min_area_rect(points: &[[i32; 2]]) -> Option<MinAreaRect> {
    let mut points: Vec<(f64, f64)> = points
        .iter()
        .map(|p| (f64::from(p[0]), f64::from(p[1])))
        .collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    points.dedup();
    if points.len() < 3 {
        return None;
    }

    let hull = convex_hull(&points);
    if hull.len() < 3 {
        return None;
    }

    let mut best: Option<RectFit> = None;
    for index in 0..hull.len() {
        let a = hull[index];
        let b = hull[(index + 1) % hull.len()];
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let length = (dx * dx + dy * dy).sqrt();
        if length < 1e-12 {
            continue;
        }
        let ux = dx / length;
        let uy = dy / length;
        let vx = -uy;
        let vy = ux;
        let mut min_u = f64::INFINITY;
        let mut max_u = f64::NEG_INFINITY;
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        for &(x, y) in &hull {
            let u = x * ux + y * uy;
            let v = x * vx + y * vy;
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
        let width = max_u - min_u;
        let height = max_v - min_v;
        let area = width * height;
        if area.is_finite() && best.is_none_or(|b| area < b.area) {
            best = Some(RectFit {
                area,
                ux,
                uy,
                vx,
                vy,
                min_u,
                max_u,
                min_v,
                max_v,
            });
        }
    }

    let fit = best?;
    let (ux, uy, vx, vy) = (fit.ux, fit.uy, fit.vx, fit.vy);
    let (min_u, max_u, min_v, max_v) = (fit.min_u, fit.max_u, fit.min_v, fit.max_v);

    let corner =
        |u: f64, v: f64| -> [f32; 2] { [(ux * u + vx * v) as f32, (uy * u + vy * v) as f32] };
    let raw = [
        corner(min_u, min_v),
        corner(max_u, min_v),
        corner(max_u, max_v),
        corner(min_u, max_v),
    ];
    let corners = order_min_box(raw);
    let width = (max_u - min_u) as f32;
    let height = (max_v - min_v) as f32;
    Some(MinAreaRect {
        corners,
        width,
        height,
    })
}

fn convex_hull(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let mut lower: Vec<(f64, f64)> = Vec::new();
    for &point in points {
        while lower.len() >= 2
            && cross(lower[lower.len() - 2], lower[lower.len() - 1], point) <= 0.0
        {
            lower.pop();
        }
        lower.push(point);
    }
    let mut upper: Vec<(f64, f64)> = Vec::new();
    for &point in points.iter().rev() {
        while upper.len() >= 2
            && cross(upper[upper.len() - 2], upper[upper.len() - 1], point) <= 0.0
        {
            upper.pop();
        }
        upper.push(point);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn order_min_box(points: Quad) -> Quad {
    let mut sorted = points;
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let left = sorted[0];
    let left2 = sorted[1];
    let right = sorted[2];
    let right2 = sorted[3];
    let (tl, bl) = if left[1] <= left2[1] {
        (left, left2)
    } else {
        (left2, left)
    };
    let (tr, br) = if right[1] <= right2[1] {
        (right, right2)
    } else {
        (right2, right)
    };
    [tl, tr, br, bl]
}

fn box_score_fast(pred: &[f32], width: usize, height: usize, corners: &Quad) -> f32 {
    if width == 0 || height == 0 {
        return 0.0;
    }
    let min_x = corners
        .iter()
        .map(|p| p[0])
        .fold(f32::INFINITY, f32::min)
        .floor()
        .clamp(0.0, (width - 1) as f32) as i32;
    let max_x = corners
        .iter()
        .map(|p| p[0])
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .clamp(0.0, (width - 1) as f32) as i32;
    let min_y = corners
        .iter()
        .map(|p| p[1])
        .fold(f32::INFINITY, f32::min)
        .floor()
        .clamp(0.0, (height - 1) as f32) as i32;
    let max_y = corners
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .clamp(0.0, (height - 1) as f32) as i32;
    if min_x > max_x || min_y > max_y {
        return 0.0;
    }

    let roi_w = (max_x - min_x + 1) as usize;
    let roi_h = (max_y - min_y + 1) as usize;
    let mut polygon = [[0.0_f64; 2]; 4];
    for (i, p) in corners.iter().enumerate() {
        polygon[i] = [
            (p[0] - min_x as f32).trunc() as f64,
            (p[1] - min_y as f32).trunc() as f64,
        ];
    }

    let mut sum = 0.0_f64;
    let mut count = 0_u64;
    let mut intersections = [0.0_f64; 4];
    for y in 0..roi_h {
        let scan_y = y as f64 + 0.5;
        let mut n = 0_usize;
        for i in 0..4 {
            let a = polygon[i];
            let b = polygon[(i + 1) % 4];
            let (ay, by) = (a[1], b[1]);
            if (ay <= scan_y && by > scan_y) || (by <= scan_y && ay > scan_y) {
                let x = a[0] + (scan_y - ay) * (b[0] - a[0]) / (by - ay);
                intersections[n] = x;
                n += 1;
            }
        }
        intersections[..n].sort_by(f64::total_cmp);
        for pair in (0..n).step_by(2) {
            if pair + 1 >= n {
                break;
            }
            let start = (intersections[pair] - 0.5).ceil() as i64;
            let end = (intersections[pair + 1] - 0.5).ceil() as i64;
            let start = start.clamp(0, roi_w as i64) as usize;
            let end = end.clamp(0, roi_w as i64) as usize;
            if start >= end {
                continue;
            }
            let row = (min_y as usize + y) * width + min_x as usize;
            for x in start..end {
                sum += f64::from(pred[row + x]);
                count += 1;
            }
        }
    }
    if count == 0 {
        0.0
    } else {
        (sum / count as f64) as f32
    }
}

fn expand_corners(corners: &Quad, distance: f64) -> Quad {
    let dx = f64::from(corners[1][0] - corners[0][0]);
    let dy = f64::from(corners[1][1] - corners[0][1]);
    let width_len = (dx * dx + dy * dy).sqrt();
    if width_len < 1e-9 {
        return *corners;
    }
    let ux = dx / width_len;
    let uy = dy / width_len;
    let vx = f64::from(corners[3][0] - corners[0][0]);
    let vy = f64::from(corners[3][1] - corners[0][1]);
    let height_len = (vx * vx + vy * vy).sqrt();
    if height_len < 1e-9 {
        return *corners;
    }
    let vx = vx / height_len;
    let vy = vy / height_len;
    let offset_u = [ux * distance, uy * distance];
    let offset_v = [vx * distance, vy * distance];
    let expand = |corner: [f32; 2], su: f64, sv: f64| -> [f32; 2] {
        [
            (f64::from(corner[0]) + su * offset_u[0] + sv * offset_v[0]) as f32,
            (f64::from(corner[1]) + su * offset_u[1] + sv * offset_v[1]) as f32,
        ]
    };
    [
        expand(corners[0], -1.0, -1.0),
        expand(corners[1], 1.0, -1.0),
        expand(corners[2], 1.0, 1.0),
        expand(corners[3], -1.0, 1.0),
    ]
}

fn scale_to_dest(quad: &mut Quad, bitmap_w: usize, bitmap_h: usize, dest_w: usize, dest_h: usize) {
    let sx = dest_w as f32 / bitmap_w as f32;
    let sy = dest_h as f32 / bitmap_h as f32;
    for point in quad.iter_mut() {
        point[0] = (point[0] * sx).round_ties_even().clamp(0.0, dest_w as f32);
        point[1] = (point[1] * sy).round_ties_even().clamp(0.0, dest_h as f32);
    }
}

fn order_points_clockwise(mut points: Quad) -> Quad {
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let mut left = [points[0], points[1]];
    let mut right = [points[2], points[3]];
    left.sort_by(|a, b| a[1].total_cmp(&b[1]));
    right.sort_by(|a, b| a[1].total_cmp(&b[1]));
    [left[0], right[0], right[1], left[1]]
}

fn clip_to_image(quad: &mut Quad, width: usize, height: usize) {
    let max_x = width.saturating_sub(1) as f32;
    let max_y = height.saturating_sub(1) as f32;
    for point in quad.iter_mut() {
        point[0] = point[0].clamp(0.0, max_x).trunc();
        point[1] = point[1].clamp(0.0, max_y).trunc();
    }
}

fn l2(a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}

fn sort_boxes(boxes: &mut Vec<Quad>, scores: &mut Vec<f32>) {
    if boxes.is_empty() {
        return;
    }
    let n = boxes.len();
    let mut y_order: Vec<usize> = (0..n).collect();
    y_order.sort_by(|&a, &b| {
        boxes[a][0][1]
            .total_cmp(&boxes[b][0][1])
            .then_with(|| a.cmp(&b))
    });
    let mut line_ids = vec![0_usize; n];
    for i in 1..n {
        let previous = boxes[y_order[i - 1]][0][1];
        let current = boxes[y_order[i]][0][1];
        line_ids[i] = line_ids[i - 1] + usize::from(current - previous >= 10.0);
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        line_ids[a]
            .cmp(&line_ids[b])
            .then_with(|| boxes[y_order[a]][0][0].total_cmp(&boxes[y_order[b]][0][0]))
            .then_with(|| a.cmp(&b))
    });
    let new_boxes = order.iter().map(|&i| boxes[y_order[i]]).collect();
    let new_scores = order.iter().map(|&i| scores[y_order[i]]).collect();
    *boxes = new_boxes;
    *scores = new_scores;
}

#[cfg(test)]
mod tests {
    use super::{order_min_box, order_points_clockwise, sort_boxes};

    #[test]
    fn min_box_ordering_is_clockwise_from_top_left() {
        let quad = [[10.0, 20.0], [50.0, 20.0], [50.0, 40.0], [10.0, 40.0]];
        let ordered = order_min_box(quad);
        assert_eq!(
            ordered,
            [[10.0, 20.0], [50.0, 20.0], [50.0, 40.0], [10.0, 40.0]]
        );
    }

    #[test]
    fn clockwise_ordering_handles_unordered_corners() {
        let quad = [[50.0, 40.0], [10.0, 20.0], [10.0, 40.0], [50.0, 20.0]];
        let ordered = order_points_clockwise(quad);
        assert_eq!(
            ordered,
            [[10.0, 20.0], [50.0, 20.0], [50.0, 40.0], [10.0, 40.0]]
        );
    }

    #[test]
    fn boxes_sort_by_line_then_x() {
        let mut boxes = vec![
            [[100.0, 40.0], [120.0, 40.0], [120.0, 50.0], [100.0, 50.0]],
            [[10.0, 10.0], [20.0, 10.0], [20.0, 20.0], [10.0, 20.0]],
            [[9.5, 11.0], [19.5, 11.0], [19.5, 21.0], [9.5, 21.0]],
        ];
        let mut scores = vec![0.9, 0.8, 0.7];
        sort_boxes(&mut boxes, &mut scores);
        assert_eq!(boxes[0][0][0], 9.5);
        assert_eq!(boxes[1][0][0], 10.0);
        assert_eq!(boxes[2][0][0], 100.0);
        assert_eq!(scores, vec![0.7, 0.8, 0.9]);
    }
}
