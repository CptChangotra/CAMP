//! The menu bar icons: CAMP's robot, alone or inside a ring that fills with the
//! chosen limit. A badge says that an agent needs you. Readable without colour.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::f32::consts::TAU;

const SIZE: u32 = 72;

pub fn gauge(used: Option<f64>, needs_you: bool, white: bool) -> Image {
    let used = used.unwrap_or(0.0) as f32;
    let (radius, half_stroke) = (31.0, 3.6);
    draw(white, |x, y| {
        let distance = x.hypot(y);
        let ring = (half_stroke + 0.5 - (distance - radius).abs()).clamp(0.0, 1.0);
        // Clockwise from the top.
        let turn = x.atan2(-y).rem_euclid(TAU) / TAU;
        let edge = ((used - turn) * TAU * radius + 0.5).clamp(0.0, 1.0);
        let filled = if used >= 0.995 { 1.0 } else { edge };
        let icon = ring * (0.32 + 0.68 * filled) + face(x, y, 15.0, false);
        if !needs_you {
            return icon;
        }
        // Set apart from the ring by a gap.
        let badge = (x - 24.0).hypot(y + 24.0);
        (icon * (badge - 14.5).clamp(0.0, 1.0)).max((11.0 - badge).clamp(0.0, 1.0))
    })
}

pub fn robot(white: bool) -> Image {
    draw(white, |x, y| face(x, y, 9.4, true))
}

/// One colour, with the opacity given for each point around the centre.
fn draw(white: bool, alpha: impl Fn(f32, f32) -> f32) -> Image {
    let ink = if white { 255 } else { 0 };
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(SIZE, SIZE);
    let middle = SIZE as f32 / 2.0 - 0.5;
    for (i, pixel) in buffer.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i as u32 % SIZE, i as u32 / SIZE);
        let alpha = alpha(x as f32 - middle, y as f32 - middle);
        *pixel = Rgba8Pixel::new(ink, ink, ink, (alpha * 255.0).round() as u8);
    }
    Image::from_rgba8(buffer)
}

/// The robot of assets/icon.svg, `scale` of that file's units to a pixel. The
/// mouth is lost at small sizes, so there the eyes grow instead.
fn face(x: f32, y: f32, scale: f32, mouth: bool) -> f32 {
    let (x, y) = (512.0 + x * scale, 497.0 + y * scale);
    // Coverage of a rounded box: centre, half size, corner radius.
    let shape = |[cx, cy, w, h, r]: [f32; 5]| {
        let dx = (x - cx).abs() - w + r;
        let dy = (y - cy).abs() - h + r;
        let distance = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
        (0.5 - distance / scale).clamp(0.0, 1.0)
    };
    let body = [
        [512.0, 560.0, 222.0, 188.0, 96.0],
        [512.0, 340.0, 18.0, 45.0, 0.0],
        [512.0, 280.0, 42.0, 42.0, 42.0],
        [240.0, 560.0, 24.0, 66.0, 24.0],
        [784.0, 560.0, 24.0, 66.0, 24.0],
    ];
    let features = if mouth {
        [
            [414.0, 530.0, 46.0, 46.0, 46.0],
            [610.0, 530.0, 46.0, 46.0, 46.0],
            [512.0, 652.0, 92.0, 18.0, 18.0],
        ]
    } else {
        [
            [414.0, 560.0, 58.0, 72.0, 58.0],
            [610.0, 560.0, 58.0, 72.0, 58.0],
            [0.0; 5],
        ]
    };
    let any = |shapes: &[[f32; 5]]| shapes.iter().map(|s| shape(*s)).fold(0.0, f32::max);
    any(&body) * (1.0 - any(&features))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_badge_marks_an_agent_that_waits() {
        let bytes = |image: Image| image.to_rgba8().unwrap().as_bytes().to_vec();
        let gauge = |needs_you| bytes(gauge(Some(0.4), needs_you, true));
        assert_ne!(gauge(true), gauge(false));
        if let Some(dir) = std::env::var_os("CAMP_DUMP_ICONS") {
            for (name, raw) in [
                ("plain", gauge(false)),
                ("badge", gauge(true)),
                ("alone", bytes(robot(true))),
            ] {
                std::fs::write(std::path::Path::new(&dir).join(name), raw).unwrap();
            }
        }
    }
}
