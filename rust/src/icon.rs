//! Dynamic tray icon generation.
//!
//! Port of `task_stack.icon`: a 64x64 RGBA image with a circular background
//! colored by configurable task-count thresholds and the task count drawn in
//! centered digits (capped at 99).

use crate::settings::DEFAULT_THRESHOLDS;

pub const SIZE: u32 = 64;
pub const BG_EMPTY: (u8, u8, u8) = (120, 120, 120);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    /// RGBA pixels, row-major, 4 bytes per pixel.
    pub rgba: Vec<u8>,
}

impl IconImage {
    pub fn pixel(&self, x: u32, y: u32) -> (u8, u8, u8, u8) {
        let idx = ((y * self.width + x) * 4) as usize;
        (
            self.rgba[idx],
            self.rgba[idx + 1],
            self.rgba[idx + 2],
            self.rgba[idx + 3],
        )
    }
}

/// W3C relative luminance (WCAG 2.x); pick black or white text for contrast.
pub fn fg_for(bg: (u8, u8, u8)) -> (u8, u8, u8) {
    fn channel(c: u8) -> f64 {
        let s = c as f64 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    let (r, g, b) = bg;
    let luminance =
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
    if luminance > 0.179 {
        (0, 0, 0)
    } else {
        (255, 255, 255)
    }
}

pub fn color_for(count: usize, thresholds: &[(i64, (u8, u8, u8))]) -> (u8, u8, u8) {
    if count == 0 {
        return BG_EMPTY;
    }
    let defaults;
    let thresholds = if thresholds.is_empty() {
        defaults = DEFAULT_THRESHOLDS.to_vec();
        &defaults[..]
    } else {
        thresholds
    };
    let mut color = thresholds.last().map(|t| t.1).unwrap_or(BG_EMPTY);
    let mut sorted: Vec<&(i64, (u8, u8, u8))> = thresholds.iter().collect();
    sorted.sort_by(|a, b| b.0.cmp(&a.0));
    for (min_count, rgb) in sorted {
        if count as i64 >= *min_count {
            color = *rgb;
            break;
        }
    }
    color
}

fn set_pixel(rgba: &mut [u8], size: u32, x: i32, y: i32, color: (u8, u8, u8)) {
    if x < 0 || y < 0 || x >= size as i32 || y >= size as i32 {
        return;
    }
    let idx = ((y as u32 * size + x as u32) * 4) as usize;
    rgba[idx] = color.0;
    rgba[idx + 1] = color.1;
    rgba[idx + 2] = color.2;
    rgba[idx + 3] = 255;
}

fn fill_rect(
    rgba: &mut [u8],
    size: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: (u8, u8, u8),
) {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let x1 = (x + w).ceil() as i32;
    let y1 = (y + h).ceil() as i32;
    for py in y0..y1 {
        for px in x0..x1 {
            set_pixel(rgba, size, px, py, color);
        }
    }
}

fn draw_digit(
    rgba: &mut [u8],
    size: u32,
    digit: u8,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    t: f32,
    color: (u8, u8, u8),
) {
    let seg: [bool; 7] = match digit {
        0 => [true, true, true, true, true, true, false],
        1 => [false, true, true, false, false, false, false],
        2 => [true, true, false, true, true, false, true],
        3 => [true, true, true, true, false, false, true],
        4 => [false, true, true, false, false, true, true],
        5 => [true, false, true, true, false, true, true],
        6 => [true, false, true, true, true, true, true],
        7 => [true, true, true, false, false, false, false],
        8 => [true, true, true, true, true, true, true],
        9 => [true, true, true, true, false, true, true],
        _ => [false; 7],
    };
    let half = t / 2.0;
    if seg[0] {
        fill_rect(rgba, size, x + half, y, w - t, t, color);
    }
    if seg[1] {
        fill_rect(rgba, size, x + w - t, y + half, t, h / 2.0 - half, color);
    }
    if seg[2] {
        fill_rect(
            rgba, size, x + w - t, y + h / 2.0, t, h / 2.0 - half, color,
        );
    }
    if seg[3] {
        fill_rect(rgba, size, x + half, y + h - t, w - t, t, color);
    }
    if seg[4] {
        fill_rect(rgba, size, x, y + h / 2.0, t, h / 2.0 - half, color);
    }
    if seg[5] {
        fill_rect(rgba, size, x, y + half, t, h / 2.0 - half, color);
    }
    if seg[6] {
        fill_rect(
            rgba, size, x + half, y + h / 2.0 - half, w - t, t, color,
        );
    }
}

pub fn make_icon(
    count: usize,
    thresholds: Option<&[(i64, (u8, u8, u8))]>,
) -> IconImage {
    let defaults = DEFAULT_THRESHOLDS.to_vec();
    let thresholds = thresholds.unwrap_or(&defaults);
    let color = color_for(count, thresholds);

    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];
    let center = SIZE as f32 / 2.0;
    let radius = SIZE as f32 / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            if dx * dx + dy * dy <= radius * radius {
                set_pixel(&mut rgba, SIZE, x as i32, y as i32, color);
            }
        }
    }

    if count > 0 {
        let label = format!("{}", count.min(99));
        let fg = fg_for(color);
        let digit_h: f32 = if label.len() == 1 { 42.0 } else { 30.0 };
        let digit_w = digit_h * 0.58;
        let thickness = digit_h * 0.16;
        let gap = digit_h * 0.18;
        let total_w = digit_w * label.len() as f32 + gap * (label.len() as f32 - 1.0);
        let start_x = (SIZE as f32 - total_w) / 2.0;
        let start_y = (SIZE as f32 - digit_h) / 2.0;
        for (i, ch) in label.chars().enumerate() {
            let digit = ch.to_digit(10).unwrap_or(0) as u8;
            let dx = start_x + i as f32 * (digit_w + gap);
            draw_digit(
                &mut rgba,
                SIZE,
                digit,
                dx,
                start_y,
                digit_w,
                digit_h,
                thickness,
                fg,
            );
        }
    }

    IconImage {
        width: SIZE,
        height: SIZE,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_icon_is_grey_and_has_no_text() {
        let icon = make_icon(0, None);
        assert_eq!((icon.width, icon.height), (64, 64));
        assert_eq!(icon.pixel(32, 32), (120, 120, 120, 255));
        assert_eq!(icon.pixel(0, 0), (0, 0, 0, 0));
    }

    #[test]
    fn default_threshold_colors() {
        assert_eq!(color_for(0, &DEFAULT_THRESHOLDS), (120, 120, 120));
        assert_eq!(color_for(1, &DEFAULT_THRESHOLDS), (70, 130, 180));
        assert_eq!(color_for(5, &DEFAULT_THRESHOLDS), (70, 130, 180));
        assert_eq!(color_for(6, &DEFAULT_THRESHOLDS), (220, 180, 0));
        assert_eq!(color_for(11, &DEFAULT_THRESHOLDS), (200, 50, 50));
    }

    #[test]
    fn foreground_contrast() {
        assert_eq!(fg_for((0, 0, 0)), (255, 255, 255));
        assert_eq!(fg_for((255, 255, 255)), (0, 0, 0));
    }

    #[test]
    fn count_is_capped_at_99() {
        let icon = make_icon(150, None);
        assert_eq!(icon.width, 64);
        // Background color still uses the real count for thresholds.
        assert_eq!(icon.pixel(10, 32), (200, 50, 50, 255));
    }
}
