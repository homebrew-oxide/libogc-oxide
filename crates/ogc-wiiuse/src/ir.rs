// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

//! Finds the sensor bar in what the camera of a remote sees and turns it into a
//! position on the screen.

use crate::dynamics::degrees;
use crate::{Orientation, Point};

/// Shape of the screen.
#[doc(alias = "aspect_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Aspect {
    #[doc(alias = "WIIUSE_ASPECT_4_3")]
    #[default]
    Normal = 0,
    #[doc(alias = "WIIUSE_ASPECT_16_9")]
    Wide = 1,
}

impl Aspect {
    /// Part of the camera picture that stands for the screen.
    fn size(self) -> (i32, i32) {
        match self {
            Aspect::Normal => (560, 420),
            Aspect::Wide => (660, 370),
        }
    }
}

#[doc(alias = "ir_position_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SensorBarPosition {
    #[doc(alias = "WIIUSE_IR_ABOVE")]
    #[default]
    AboveScreen = 0,
    #[doc(alias = "WIIUSE_IR_BELOW")]
    BelowScreen = 1,
}

/// Light that the camera sees.
#[doc(alias = "ir_dot_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dot {
    pub visible: bool,
    /// Position from 0 to 1023.
    pub x: u16,
    /// Position from 0 to 767.
    pub y: u16,
    /// Size from 0 to 15. Zero while an extension takes the room in the report.
    pub size: u8,
}

/// The two ends of the sensor bar, the left one first. A unit is half of the
/// width of the camera picture.
#[doc(alias = "sb_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SensorBar {
    /// As the camera sees them.
    pub dots: [Point<f32>; 2],
    /// Turned by the roll of the remote.
    pub level_dots: [Point<f32>; 2],
    /// Turned so that the bar is level.
    pub rotated_dots: [Point<f32>; 2],
    /// Angle between the remote and the bar in degrees.
    pub angle: f32,
    /// Part of the angle that the roll does not explain.
    pub off_angle: f32,
    /// Inverse of the width. The narrowest candidate wins.
    pub score: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tracking {
    /// The bar was never seen.
    #[default]
    Dead,
    Good,
    /// One end is guessed.
    Single,
    Lost,
}

/// What the camera sees and where the remote points.
#[doc(alias = "ir_t")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ir {
    pub dots: [Dot; 4],
    /// Number of visible dots.
    pub visible_dots: u8,
    tracking: Tracking,
    pub sensor_bar: SensorBar,
    /// Middle of the bar in the camera picture, if the bar is in sight.
    pub raw: Option<Point<f32>>,
    /// Width of the bar in pixels of the camera.
    pub width: f32,
    /// Distance to the bar in meters.
    pub distance: f32,
    /// Angle between the remote and the bar in degrees.
    pub angle: f32,
    /// Raw position after smoothing. Outlives short interruptions.
    pub smooth: Option<Point<f32>>,
    /// Position on the screen, if the remote points there.
    pub position: Option<Point<f32>>,
    /// Smoothing works on this position even while it is not valid.
    smoothed: Point<f32>,
    errors: u8,
    glitches: u8,
    pub(crate) aspect: Aspect,
    pub(crate) sensor_bar_position: SensorBarPosition,
    pub(crate) resolution: (u32, u32),
}

impl Default for Ir {
    fn default() -> Ir {
        let mut ir = Ir {
            dots: [Dot::default(); 4],
            visible_dots: 0,
            tracking: Tracking::Dead,
            sensor_bar: SensorBar::default(),
            raw: None,
            width: 0.0,
            distance: 0.0,
            angle: 0.0,
            smooth: None,
            position: None,
            smoothed: Point::default(),
            errors: 0,
            glitches: 0,
            aspect: Aspect::Normal,
            sensor_bar_position: SensorBarPosition::AboveScreen,
            resolution: (0, 0),
        };
        ir.set_aspect(Aspect::Normal);
        ir
    }
}

/// Halves of the camera picture in pixels.
const WIDTH: f32 = 512.0;
const HEIGHT: f32 = 384.0;
/// Steepest sensor bar, 35 degrees.
const MAX_SLOPE: f32 = 0.7;
/// Narrowest sensor bar, in halves of the camera picture.
const MIN_WIDTH: f32 = 0.1;
/// Size of the ends of a bar in relation to its width, in centimeters.
const DOT_WIDTH_RATIO: f32 = 2.25 / 19.5;
const DOT_HEIGHT_RATIO: f32 = 1.0 / 19.5;
/// Width of the bar in pixels from a distance of one meter.
const WIDTH_AT_ONE_METER: f32 = 256.0;
/// Meters from the middle to the edge of the view from a distance of one meter.
const FIELD_OF_VIEW: f32 = 0.39;

const SMOOTH_RADIUS: f32 = 8.0;
const SMOOTH_SPEED: f32 = 0.25;
const SMOOTH_DEAD_ZONE: f32 = 2.5;
/// Reports without the bar until the position counts as unknown.
const MAX_ERRORS: u8 = 8;
/// Reports with a far position until it counts as real.
const MAX_GLITCHES: u8 = 5;
const GLITCH_DISTANCE: f32 = 150.0 * 150.0;

impl Ir {
    /// Also resets the resolution to the size that suits the shape.
    pub(crate) fn set_aspect(&mut self, aspect: Aspect) {
        let (width, height) = aspect.size();
        self.aspect = aspect;
        self.resolution = (width as u32, height as u32);
    }

    /// Distance from the middle of the bar to the middle of the screen.
    fn offset(&self) -> i32 {
        let above = match self.aspect {
            Aspect::Normal => 420 / 2 - 100,
            Aspect::Wide => 370 / 2 - 70,
        };
        match self.sensor_bar_position {
            SensorBarPosition::AboveScreen => above,
            SensorBarPosition::BelowScreen => -above,
        }
    }

    /// Decodes the short form, which has no sizes.
    #[doc(alias = "calculate_basic_ir")]
    pub(crate) fn read_basic(&mut self, data: &[u8; 10]) {
        let (pairs, _) = self.dots.as_chunks_mut::<2>();
        for (dots, data) in pairs.iter_mut().zip(data.as_chunks::<5>().0) {
            let high = data[2];
            dots[0] = dot(data[0], data[1], high >> 4, high >> 6, 0);
            dots[1] = dot(data[3], data[4], high, high >> 2, 0);
        }
    }

    #[doc(alias = "calculate_extended_ir")]
    pub(crate) fn read_extended(&mut self, data: &[u8; 12]) {
        for (out, data) in self.dots.iter_mut().zip(data.as_chunks::<3>().0) {
            let high = data[2];
            *out = dot(data[0], data[1], high >> 4, high >> 6, high & 0xf);
        }
    }

    /// Keeps what the last report led to and takes over the dots and the
    /// settings from the remote.
    pub(crate) fn continue_from(&self, last: &Ir) -> Ir {
        Ir {
            dots: self.dots,
            aspect: self.aspect,
            sensor_bar_position: self.sensor_bar_position,
            resolution: self.resolution,
            ..*last
        }
    }

    /// Drops positions that no report confirms.
    pub(crate) fn invalidate(&mut self) {
        self.raw = None;
        self.smooth = None;
        self.position = None;
    }

    /// Works out where the remote points, and its yaw.
    #[doc(alias = "interpret_ir_data")]
    pub(crate) fn update(&mut self, orientation: &mut Orientation) {
        self.find_sensor_bar(orientation.roll);
        if let Some(raw) = self.raw {
            self.angle = self.sensor_bar.angle;
            self.distance = WIDTH_AT_ONE_METER / self.width;
            orientation.yaw = yaw(raw.x);
            if self.errors >= MAX_ERRORS {
                self.smoothed = raw;
                self.glitches = 0;
            } else {
                let (dx, dy) = (raw.x - self.smoothed.x, raw.y - self.smoothed.y);
                let glitch = dx * dx + dy * dy > GLITCH_DISTANCE;
                if glitch && self.glitches <= MAX_GLITCHES {
                    self.glitches += 1;
                } else {
                    self.glitches = 0;
                    self.move_towards(raw);
                }
            }
            self.smooth = Some(self.smoothed);
            self.errors = 0;
        } else if self.errors >= MAX_ERRORS {
            self.smooth = None;
        } else {
            self.smooth = Some(self.smoothed);
            self.errors += 1;
        }
        self.position = self.smooth.and_then(|smooth| self.screen_position(smooth));
    }

    #[doc(alias = "apply_ir_smoothing")]
    fn move_towards(&mut self, raw: Point<f32>) {
        let Point { x, y } = &mut self.smoothed;
        let (dx, dy) = (raw.x - *x, raw.y - *y);
        let distance = libm::sqrtf(dx * dx + dy * dy);
        if distance >= SMOOTH_RADIUS {
            let angle = libm::atan2f(dy, dx);
            *x = raw.x - libm::cosf(angle) * SMOOTH_RADIUS;
            *y = raw.y - libm::sinf(angle) * SMOOTH_RADIUS;
        } else if distance > SMOOTH_DEAD_ZONE {
            *x += dx * SMOOTH_SPEED;
            *y += dy * SMOOTH_SPEED;
        }
    }

    fn screen_position(&self, Point { x, y }: Point<f32>) -> Option<Point<f32>> {
        let (width, height) = self.aspect.size();
        let offset = self.offset() as f32;
        let (left, top) = (((1024 - width) / 2) as f32, ((768 - height) / 2) as f32);
        let (width, height) = (width as f32, height as f32);
        let y = y - offset;
        let on_screen = (left..=left + width).contains(&x) && (top..=top + height).contains(&y);
        on_screen.then_some(Point {
            x: (x - left) / width * self.resolution.0 as f32,
            y: (y - top) / height * self.resolution.1 as f32,
        })
    }

    #[doc(alias = "find_sensorbar")]
    fn find_sensor_bar(&mut self, roll: f32) {
        let mut dots = [Point::default(); 4];
        let mut count = 0;
        for dot in self.dots.iter().filter(|dot| dot.visible) {
            dots[count] = Point {
                x: (f32::from(dot.x) - WIDTH) / WIDTH,
                y: (f32::from(dot.y) - HEIGHT) / WIDTH,
            };
            count += 1;
        }
        self.visible_dots = count as u8;
        let dots = &dots[..count];
        if dots.is_empty() {
            if self.tracking != Tracking::Dead {
                self.tracking = Tracking::Lost;
            }
            self.width = 0.0;
            self.raw = None;
            return;
        }

        let mut best: Option<SensorBar> = None;
        for (first, &a) in dots.iter().enumerate() {
            for (second, &b) in dots.iter().enumerate().skip(first + 1) {
                let others = dots.iter().enumerate();
                let others = others.filter(|&(i, _)| i != first && i != second);
                if let Some(bar) = candidate([a, b], others.map(|(_, &dot)| dot), roll)
                    && best.is_none_or(|best| bar.score > best.score)
                {
                    best = Some(bar);
                }
            }
        }
        let bar = match best {
            Some(bar) => {
                self.tracking = Tracking::Good;
                bar
            }
            None if self.tracking == Tracking::Dead => {
                self.width = 0.0;
                self.raw = None;
                return;
            }
            None => {
                self.tracking = Tracking::Single;
                self.guess(dots, roll)
            }
        };
        let [left, right] = bar.rotated_dots;
        self.raw = Some(Point {
            x: (left.x + right.x) / 2.0 * WIDTH + WIDTH,
            y: (left.y + right.y) / 2.0 * WIDTH + HEIGHT,
        });
        self.width = (right.x - left.x) * WIDTH;
        self.sensor_bar = bar;
    }

    /// Takes the dot that is closest to an end of the last bar for this end and
    /// puts the other end where it would be.
    fn guess(&self, dots: &[Point<f32>], roll: f32) -> SensorBar {
        let last = &self.sensor_bar;
        let mut best = (f32::INFINITY, 0, Point::default());
        for &dot in dots {
            let dot = rotate(dot, roll);
            for (end, old) in last.level_dots.iter().enumerate() {
                let (dx, dy) = (dot.x - old.x, dot.y - old.y);
                let distance = dx * dx + dy * dy;
                if distance < best.0 {
                    best = (distance, end, dot);
                }
            }
        }
        let (_, end, dot) = best;
        let (seen, unseen) = (last.level_dots[end], last.level_dots[end ^ 1]);
        let mut level_dots = [dot; 2];
        level_dots[end ^ 1] = Point {
            x: unseen.x - seen.x + dot.x,
            y: unseen.y - seen.y + dot.y,
        };
        let [left, right] = level_dots;
        SensorBar {
            dots: level_dots.map(|dot| rotate(dot, -roll)),
            level_dots,
            rotated_dots: level_dots.map(|dot| rotate(dot, last.off_angle)),
            angle: last.off_angle + roll,
            // The angle drifts otherwise.
            off_angle: slope(left, right),
            score: 0.0,
        }
    }
}

fn dot(x: u8, y: u8, x_high: u8, y_high: u8, size: u8) -> Dot {
    let x = u16::from(x) | u16::from(x_high & 3) << 8;
    let y = u16::from(y) | u16::from(y_high & 3) << 8;
    Dot {
        visible: y != 1023,
        x: 1023 - x,
        y,
        size,
    }
}

/// Checks whether two dots can be the ends of a sensor bar.
fn candidate(
    dots: [Point<f32>; 2],
    mut others: impl Iterator<Item = Point<f32>>,
    roll: f32,
) -> Option<SensorBar> {
    let mut dots = dots;
    let mut level_dots = dots.map(|dot| rotate(dot, roll));
    if level_dots[0].x > level_dots[1].x {
        dots.swap(0, 1);
        level_dots.swap(0, 1);
    }
    let [left, right] = level_dots;
    if libm::fabsf((right.y - left.y) / (right.x - left.x)) > MAX_SLOPE {
        return None;
    }
    let off_angle = slope(left, right);
    let angle = off_angle + roll;
    let rotated_dots = dots.map(|dot| rotate(dot, angle));
    let [left, right] = rotated_dots;
    let width = right.x - left.x;
    // Both dots in the same place give no number.
    if width < MIN_WIDTH || width.is_nan() {
        return None;
    }
    // The bar has nothing between its ends.
    let (border_x, border_y) = (DOT_WIDTH_RATIO * width, DOT_HEIGHT_RATIO * width);
    let in_between = others.any(|dot| {
        let dot = rotate(dot, angle);
        left.x + border_x < dot.x
            && right.x - border_x > dot.x
            && left.y + border_y > dot.y
            && left.y - border_y < dot.y
    });
    (!in_between).then_some(SensorBar {
        dots,
        level_dots,
        rotated_dots,
        angle,
        off_angle,
        score: 1.0 / width,
    })
}

/// Angle in degrees that makes the line between two dots level.
fn slope(left: Point<f32>, right: Point<f32>) -> f32 {
    -degrees(libm::atan2f(right.y - left.y, right.x - left.x))
}

fn rotate(dot: Point<f32>, angle: f32) -> Point<f32> {
    if angle == 0.0 {
        return dot;
    }
    let (sin, cos) = libm::sincosf(angle.to_radians());
    Point {
        x: cos * dot.x - sin * dot.y,
        y: sin * dot.x + cos * dot.y,
    }
}

#[doc(alias = "calc_yaw")]
fn yaw(x: f32) -> f32 {
    degrees(libm::atanf((x - WIDTH) * (FIELD_OF_VIEW / WIDTH)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(dots: [Option<(u16, u16)>; 4]) -> [u8; 12] {
        let mut data = [0xff; 12];
        for (out, dot) in data.as_chunks_mut::<3>().0.iter_mut().zip(dots) {
            if let Some((x, y)) = dot {
                let x = 1023 - x;
                out[0] = x as u8;
                out[1] = y as u8;
                out[2] = ((y >> 8) << 6 | (x >> 8) << 4) as u8 | 3;
            }
        }
        data
    }

    fn is_close(point: Option<Point<f32>>, x: f32, y: f32) -> bool {
        point.is_some_and(|point| (point.x - x).abs() < 0.01 && (point.y - y).abs() < 0.01)
    }

    #[test]
    fn dots_are_decoded() {
        let mut ir = Ir::default();
        ir.read_extended(&report([Some((400, 300)), None, None, Some((1, 767))]));
        let seen = |x, y, size| Dot {
            visible: true,
            x,
            y,
            size,
        };
        assert_eq!(ir.dots[0], seen(400, 300, 3));
        assert!(!ir.dots[1].visible);
        assert_eq!(ir.dots[3], seen(1, 767, 3));

        ir.read_basic(&[
            0x34,
            0x12,
            0b10_01_00_11,
            0x56,
            0x78,
            0xff,
            0xff,
            0xff,
            0xff,
            0xff,
        ]);
        assert_eq!(ir.dots[0], seen(1023 - 0x134, 0x212, 0));
        assert_eq!(ir.dots[1], seen(1023 - 0x356, 0x078, 0));
        assert!(!ir.dots[2].visible && !ir.dots[3].visible);
    }

    #[test]
    fn sensor_bar_is_followed_like_upstream() {
        let mut ir = Ir {
            resolution: (639, 479),
            ..Ir::default()
        };
        let mut look = |dots, roll| {
            let mut orientation = Orientation {
                roll,
                ..Orientation::default()
            };
            ir.read_extended(&report(dots));
            ir.update(&mut orientation);
            (ir, orientation.yaw)
        };
        let dot = |x, y| Some((x, y));

        let (seen, yaw) = look([dot(400, 300), dot(600, 310), None, None], 0.0);
        assert!(is_close(seen.raw, 496.07, 305.698));
        assert!((seen.width - 200.25).abs() < 0.01);
        assert!((seen.distance - 1.2784).abs() < 0.001);
        assert!((seen.angle + 2.86241).abs() < 0.001);
        assert!((yaw + 0.695208).abs() < 0.001);
        assert_eq!(seen.position, None);

        look([dot(402, 303), dot(604, 313), None, None], 0.0);
        look([dot(420, 320), dot(624, 330), None, None], 0.0);
        let (seen, _) = look([dot(418, 322), dot(622, 331), dot(520, 600), None], 3.0);
        assert!(is_close(seen.raw, 517.458, 326.203));
        // Either end is enough once the bar is known.
        let (seen, _) = look([dot(425, 330), None, None, None], 3.0);
        assert!(is_close(seen.raw, 524.804, 333.887));
        let (seen, _) = look([None, dot(628, 338), None, None], 3.0);
        assert!(is_close(seen.raw, 523.761, 332.932));

        let (seen, _) = look([None; 4], 0.0);
        assert_eq!((seen.raw, seen.visible_dots), (None, 0));
        assert!(seen.smooth.is_some());

        // The smooth position gives up its start in the corner by now.
        let four = [dot(420, 320), dot(520, 325), dot(624, 330), dot(50, 700)];
        let (seen, _) = look(four, 0.0);
        assert!(is_close(seen.raw, 466.981, 324.674));
        assert!(is_close(seen.smooth, 460.413, 320.107));
        assert!(is_close(seen.position, 260.635, 41.1796));
        // One jump does not count.
        let (seen, _) = look([dot(900, 100), dot(1000, 700), None, None], 0.0);
        assert!(is_close(seen.position, 260.635, 41.1796));

        for _ in 0..MAX_ERRORS {
            assert!(look([None; 4], 0.0).0.position.is_some());
        }
        assert_eq!(look([None; 4], 0.0).0.position, None);
    }

    #[test]
    fn any_dots_are_safe() {
        let mut ir = Ir::default();
        let mut seed = 1u32;
        for _ in 0..5000 {
            let data = core::array::from_fn(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (seed >> 16) as u8
            });
            let mut orientation = Orientation {
                roll: (seed >> 20) as f32 / 10.0 - 200.0,
                ..Orientation::default()
            };
            ir.read_extended(&data);
            ir.update(&mut orientation);
            assert!(orientation.yaw.is_finite() && ir.angle.is_finite());
        }
        // All dots in the same place.
        ir.read_extended(&[0; 12]);
        ir.update(&mut Orientation::default());
        assert!(ir.raw.is_none_or(|raw| raw.x.is_finite()));
    }
}
