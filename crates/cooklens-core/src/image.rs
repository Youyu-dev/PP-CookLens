use std::cmp::min;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Row-major pixels packed as ARGB, matching `BufferedImage.getRGB` in the Kotlin desktop build.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RgbaFrame {
    pub width: usize,
    pub height: usize,
    pub argb: Vec<u32>,
}

impl RgbaFrame {
    pub fn new(width: usize, height: usize, argb: Vec<u32>) -> Self {
        assert!(width > 0 && height > 0, "frame dimensions must be positive");
        assert_eq!(argb.len(), width * height, "pixel count mismatch");
        Self {
            width,
            height,
            argb,
        }
    }

    pub fn crop(&self, rect: Rect) -> Self {
        let x0 = rect.x.clamp(0, self.width as i32 - 1) as usize;
        let y0 = rect.y.clamp(0, self.height as i32 - 1) as usize;
        let width = (rect.w.max(1) as usize).min(self.width - x0);
        let height = (rect.h.max(1) as usize).min(self.height - y0);
        let mut argb = Vec::with_capacity(width * height);
        for row in y0..y0 + height {
            let start = row * self.width + x0;
            argb.extend_from_slice(&self.argb[start..start + width]);
        }
        Self::new(width, height, argb)
    }

    pub fn to_gray(&self) -> GrayImage {
        let data = self
            .argb
            .iter()
            .map(|pixel| {
                let red = ((pixel >> 16) & 0xff) as f32;
                let green = ((pixel >> 8) & 0xff) as f32;
                let blue = (pixel & 0xff) as f32;
                0.299 * red + 0.587 * green + 0.114 * blue
            })
            .collect();
        GrayImage::new(self.width, self.height, data)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GrayImage {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

impl GrayImage {
    pub fn new(width: usize, height: usize, data: Vec<f32>) -> Self {
        assert!(width > 0 && height > 0, "image dimensions must be positive");
        assert_eq!(data.len(), width * height, "pixel count mismatch");
        Self {
            width,
            height,
            data,
        }
    }

    pub fn resize_bilinear(&self, new_width: usize, new_height: usize) -> Self {
        assert!(
            new_width > 0 && new_height > 0,
            "resize dimensions must be positive"
        );
        let mut output = vec![0.0; new_width * new_height];
        let scale_x = self.width as f32 / new_width as f32;
        let scale_y = self.height as f32 / new_height as f32;
        for y in 0..new_height {
            let fy = (((y as f32 + 0.5) * scale_y) - 0.5).clamp(0.0, (self.height - 1) as f32);
            let y0 = fy.floor() as usize;
            let y1 = min(y0 + 1, self.height - 1);
            let wy = fy - y0 as f32;
            for x in 0..new_width {
                let fx = (((x as f32 + 0.5) * scale_x) - 0.5).clamp(0.0, (self.width - 1) as f32);
                let x0 = fx.floor() as usize;
                let x1 = min(x0 + 1, self.width - 1);
                let wx = fx - x0 as f32;
                let top = self.data[y0 * self.width + x0] * (1.0 - wx)
                    + self.data[y0 * self.width + x1] * wx;
                let bottom = self.data[y1 * self.width + x0] * (1.0 - wx)
                    + self.data[y1 * self.width + x1] * wx;
                output[y * new_width + x] = top * (1.0 - wy) + bottom * wy;
            }
        }
        Self::new(new_width, new_height, output)
    }

    pub fn otsu_binarized(&self) -> Self {
        let mut histogram = [0usize; 256];
        for value in &self.data {
            histogram[(*value as i32).clamp(0, 255) as usize] += 1;
        }
        let total = self.data.len() as f64;
        let sum_all: f64 = histogram
            .iter()
            .enumerate()
            .map(|(value, count)| value as f64 * *count as f64)
            .sum();
        let (mut background_weight, mut background_sum, mut best, mut threshold) =
            (0.0_f64, 0.0_f64, -1.0_f64, 127_i32);
        for (value, count) in histogram.iter().enumerate() {
            background_weight += *count as f64;
            if background_weight == 0.0 {
                continue;
            }
            let foreground_weight = total - background_weight;
            if foreground_weight == 0.0 {
                break;
            }
            background_sum += value as f64 * *count as f64;
            let background_mean = background_sum / background_weight;
            let foreground_mean = (sum_all - background_sum) / foreground_weight;
            let between =
                background_weight * foreground_weight * (background_mean - foreground_mean).powi(2);
            if between > best {
                best = between;
                threshold = value as i32;
            }
        }
        let foreground_above = self
            .data
            .iter()
            .filter(|value| **value > threshold as f32)
            .count()
            < self.data.len() / 2;
        let data = self
            .data
            .iter()
            .map(|value| {
                if (*value > threshold as f32) == foreground_above {
                    255.0
                } else {
                    0.0
                }
            })
            .collect();
        Self::new(self.width, self.height, data)
    }

    pub fn binary_key(&self) -> String {
        let small = self.resize_bilinear(32, 8).otsu_binarized();
        small
            .data
            .iter()
            .map(|value| if *value > 127.0 { '1' } else { '0' })
            .collect()
    }
}

pub fn ncc(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len(), "NCC inputs must have equal lengths");
    if a.is_empty() {
        return 0.0;
    }
    let mean_a = (a.iter().map(|value| *value as f64).sum::<f64>() / a.len() as f64) as f32;
    let mean_b = (b.iter().map(|value| *value as f64).sum::<f64>() / b.len() as f64) as f32;
    let (mut numerator, mut denominator_a, mut denominator_b) = (0.0_f32, 0.0_f32, 0.0_f32);
    for (a, b) in a.iter().zip(b) {
        let x = *a - mean_a;
        let y = *b - mean_b;
        numerator += x * y;
        denominator_a += x * x;
        denominator_b += y * y;
    }
    let denominator = (denominator_a * denominator_b).sqrt();
    if denominator < 1e-6 {
        0.0
    } else {
        numerator / denominator
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_clamps_roi_and_grayscale_keeps_fractional_luma() {
        let frame = RgbaFrame::new(
            2,
            2,
            vec![0xffff_0000, 0xff00_ff00, 0xff00_00ff, 0xffff_ffff],
        );
        assert_eq!(
            frame
                .crop(Rect {
                    x: 1,
                    y: 1,
                    w: 8,
                    h: 8
                })
                .argb,
            vec![0xffff_ffff]
        );
        let gray = frame.to_gray();
        assert!((gray.data[0] - 76.245).abs() < 0.001);
    }

    #[test]
    fn otsu_marks_the_minority_light_class_as_foreground() {
        let data = (0..8)
            .map(|index| if index % 4 == 1 { 230.0 } else { 30.0 })
            .collect();
        let binary = GrayImage::new(4, 2, data).otsu_binarized();
        assert_eq!(binary.data[1], 255.0);
        assert_eq!(binary.data[0], 0.0);
    }

    #[test]
    fn ncc_returns_one_for_identical_signal_and_zero_for_constant_signal() {
        let sample = [1.0, 2.0, 3.0, 4.0];
        assert!(ncc(&sample, &sample) > 0.999);
        assert_eq!(ncc(&[1.0, 1.0], &[2.0, 2.0]), 0.0);
    }
}
