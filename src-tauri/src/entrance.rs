//! The secret knock: remembering a drawn shape and recognising it again.
//!
//! The shape is only the door. It has to be readable before any password is
//! typed, so it is stored unencrypted and protects nothing by itself.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub type Point = (f64, f64);

pub const HIDE_KEYS: [&str; 3] = ["Ctrl+Space", "Ctrl+Q", "F9"];
/// How often the shape is drawn when choosing it.
pub const REPEATS: usize = 3;

const FILE: &str = "entrance.json";
const POINTS: usize = 64;
/// Smallest drawing that counts, in pixels.
const MIN_SIZE: f64 = 100.0;
/// How far apart two drawings may be on average, compared to their size.
const MAX_DISTANCE: f64 = 0.13;
/// How much the pen must go the same way: 1 is always, 0 is unrelated.
const MIN_SAME_WAY: f64 = 0.86;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entrance {
    drawings: Vec<Vec<Point>>,
    pub hide_key: String,
    /// Set when someone switched off starting with Windows, so it stays off.
    #[serde(default)]
    pub no_startup: bool,
}

fn distance(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn length(line: &[Point]) -> f64 {
    line.windows(2).map(|p| distance(p[0], p[1])).sum()
}

fn bounds(line: &[Point]) -> (f64, f64) {
    let side = |value: fn(&Point) -> f64| {
        let (low, high) = line
            .iter()
            .map(value)
            .fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
        high - low
    };
    (side(|p| p.0), side(|p| p.1))
}

/// Turns a drawing into 64 evenly spaced points around the middle, one unit
/// big, so that its place, size and speed do not matter.
fn normalise(drawing: &[Point]) -> Option<Vec<Point>> {
    if drawing.len() < 2 || drawing.iter().any(|p| !p.0.is_finite() || !p.1.is_finite()) {
        return None;
    }
    let (width, height) = bounds(drawing);
    let size = width.max(height);
    if size < MIN_SIZE {
        return None;
    }

    let gap = length(drawing) / (POINTS - 1) as f64;
    let mut even = vec![drawing[0]];
    let mut walked = 0.0;
    for pair in drawing.windows(2) {
        let step = distance(pair[0], pair[1]);
        while step > 0.0 && even.len() < POINTS && even.len() as f64 * gap <= walked + step {
            let part = (even.len() as f64 * gap - walked) / step;
            even.push((
                pair[0].0 + (pair[1].0 - pair[0].0) * part,
                pair[0].1 + (pair[1].1 - pair[0].1) * part,
            ));
        }
        walked += step;
    }
    // Rounding can leave out the very last point
    even.resize(POINTS, *drawing.last()?);

    let n = POINTS as f64;
    let middle = even.iter().fold((0.0, 0.0), |m, p| (m.0 + p.0 / n, m.1 + p.1 / n));
    Some(even.iter().map(|p| ((p.0 - middle.0) / size, (p.1 - middle.1) / size)).collect())
}

/// Compares two normalised drawings.
fn alike(a: &[Point], b: &[Point]) -> bool {
    if a.len() != POINTS || b.len() != POINTS {
        return false;
    }
    let apart = a.iter().zip(b).map(|(a, b)| distance(*a, *b)).sum::<f64>() / POINTS as f64;

    // Directions over a few points at a time, so a shaky hand does not matter
    const SPAN: usize = 6;
    let ways: Vec<f64> = (0..POINTS - SPAN)
        .map(|i| {
            let way = |l: &[Point]| (l[i + SPAN].0 - l[i].0, l[i + SPAN].1 - l[i].1);
            let ((ax, ay), (bx, by)) = (way(a), way(b));
            let sizes = ax.hypot(ay) * bx.hypot(by);
            if sizes == 0.0 { 0.0 } else { (ax * bx + ay * by) / sizes }
        })
        .collect();
    let same_way = ways.iter().sum::<f64>() / ways.len() as f64;
    apart <= MAX_DISTANCE && same_way >= MIN_SAME_WAY
}

/// Checks the drawings made so far while choosing a shape.
pub fn check(drawings: &[Vec<Point>]) -> Result<Vec<Vec<Point>>, String> {
    let shapes: Option<Vec<_>> = drawings.iter().map(|d| normalise(d)).collect();
    let shapes = shapes.ok_or("That was too small. Draw it bigger.")?;
    for drawing in drawings {
        let (width, height) = bounds(drawing);
        if length(drawing) < 1.5 * width.hypot(height) {
            return Err("That is too simple and could happen by accident. Add a turn or two.".into());
        }
    }
    if shapes.iter().skip(1).any(|s| !alike(&shapes[0], s)) {
        return Err("That was not the same shape. Try that one again.".into());
    }
    Ok(shapes)
}

impl Entrance {
    pub fn new(drawings: &[Vec<Point>], hide_key: &str) -> Result<Entrance, String> {
        if drawings.len() != REPEATS {
            return Err(format!("Draw the shape {REPEATS} times."));
        }
        let mut entrance = Entrance { drawings: check(drawings)?, hide_key: String::new(), no_startup: false };
        entrance.set_hide_key(hide_key)?;
        Ok(entrance)
    }

    pub fn set_hide_key(&mut self, key: &str) -> Result<(), String> {
        if !HIDE_KEYS.contains(&key) {
            return Err("Unknown hide key.".into());
        }
        self.hide_key = key.to_owned();
        Ok(())
    }

    pub fn opens_with(&self, drawing: &[Point]) -> bool {
        normalise(drawing).is_some_and(|d| self.drawings.iter().any(|known| alike(known, &d)))
    }

    /// A missing or broken file means no knock. The app then opens normally.
    pub fn load(dir: &Path) -> Option<Entrance> {
        let entrance: Entrance = serde_json::from_slice(&fs::read(dir.join(FILE)).ok()?).ok()?;
        let good = entrance.drawings.len() == REPEATS
            && entrance.drawings.iter().all(|d| d.len() == POINTS)
            && HIDE_KEYS.contains(&entrance.hide_key.as_str());
        good.then_some(entrance)
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let temp = dir.join("entrance.partial");
        let json = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        fs::write(&temp, json)
            .and_then(|_| fs::rename(&temp, dir.join(FILE)))
            .map_err(|e| format!("Could not save the knock: {e}"))
    }

    pub fn remove(dir: &Path) -> Result<(), String> {
        match fs::remove_file(dir.join(FILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("Could not remove the knock: {e}"))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn path(corners: &[Point]) -> Vec<Point> {
        corners
            .windows(2)
            .flat_map(|p| {
                (0..40).map(move |i| {
                    let t = i as f64 / 40.0;
                    (p[0].0 + (p[1].0 - p[0].0) * t, p[0].1 + (p[1].1 - p[0].1) * t)
                })
            })
            .chain(corners.last().copied())
            .collect()
    }

    fn circle(turn: f64) -> Vec<Point> {
        (0..=100).map(|i| i as f64 / 100.0 * TAU * turn).map(|a| (200.0 * a.sin(), -200.0 * a.cos())).collect()
    }

    fn shapes() -> Vec<(&'static str, Vec<Point>)> {
        let star = (0..=5).map(|i| i as f64 * 0.4 * TAU).map(|a| (200.0 * a.sin(), -200.0 * a.cos()));
        vec![
            ("z", path(&[(0., 0.), (300., 0.), (0., 300.), (300., 300.)])),
            ("mirrored z", path(&[(300., 0.), (0., 0.), (300., 300.), (0., 300.)])),
            ("n", path(&[(0., 300.), (0., 0.), (300., 300.), (300., 0.)])),
            ("m", path(&[(0., 300.), (75., 0.), (150., 300.), (225., 0.), (300., 300.)])),
            ("square", path(&[(0., 0.), (300., 0.), (300., 300.), (0., 300.), (0., 0.)])),
            ("triangle", path(&[(150., 0.), (300., 300.), (0., 300.), (150., 0.)])),
            ("star", path(&star.collect::<Vec<_>>())),
            ("circle", circle(1.0)),
            ("circle the other way", circle(-1.0)),
        ]
    }

    /// The same shape by an imperfect hand: moved, resized, stretched, tilted,
    /// each corner a little off, shaky, and at uneven speed.
    fn by_hand(shape: &[Point], seed: u64) -> Vec<Point> {
        let mut x = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
        let mut rnd = move |by: f64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 10_001) as f64 / 5_000.0 * by - by
        };
        let (size, stretch, tilt) = (1.0 + rnd(0.4), 1.0 + rnd(0.12), rnd(0.12));
        let (dx, dy) = (rnd(500.0), rnd(500.0));
        let waves: Vec<_> = (0..4).map(|_| (rnd(9.0), rnd(9.0), rnd(3.0))).collect();
        let mut out = vec![];
        for (i, p) in shape.iter().enumerate() {
            if i % 3 == 1 && rnd(1.0) > 0.0 {
                continue;
            }
            let t = i as f64 / shape.len() as f64;
            let (mut px, mut py) = (p.0 * stretch, p.1);
            for (n, (ax, ay, phase)) in waves.iter().enumerate() {
                let wave = (t * TAU * (n + 1) as f64 / 2.0 + phase).sin();
                (px, py) = (px + ax * wave, py + ay * wave);
            }
            let (px, py) = (px * tilt.cos() - py * tilt.sin(), px * tilt.sin() + py * tilt.cos());
            out.push(((px * size + dx + rnd(1.5)).round(), (py * size + dy + rnd(1.5)).round()));
        }
        out
    }

    fn learn(shape: &[Point], seed: u64) -> Result<Entrance, String> {
        let drawings: Vec<_> = (0..3).map(|n| by_hand(shape, seed + n)).collect();
        Entrance::new(&drawings, "F9")
    }

    #[test]
    fn opens_for_its_own_shape_only() {
        for (name, shape) in shapes() {
            let entrance = learn(&shape, 1).unwrap_or_else(|e| panic!("{name}: {e}"));
            let opened = (100..400).filter(|n| entrance.opens_with(&by_hand(&shape, *n))).count();
            assert!(opened >= 294, "{name} opened {opened} of 300");
            for (other, wrong) in shapes().iter().filter(|s| s.0 != name) {
                // Drawn from the top, these two are too alike for a shaky hand
                if [name, *other].iter().all(|n| ["circle", "triangle"].contains(n)) {
                    continue;
                }
                let opened = (100..400).filter(|n| entrance.opens_with(&by_hand(wrong, *n))).count();
                assert_eq!(opened, 0, "{name} opened for {other}");
            }
            let mut backwards = shape.clone();
            backwards.reverse();
            assert!(!entrance.opens_with(&backwards), "{name} opened backwards");
            assert!(!entrance.opens_with(&shape[..shape.len() * 6 / 10]), "{name} opened half done");
        }
    }

    #[test]
    fn aimless_moves_do_not_open() {
        let known: Vec<_> = shapes().iter().map(|s| learn(&s.1, 1).unwrap()).collect();
        for seed in 1..2_000u64 {
            let corners: Vec<Point> = (0..2 + seed % 6)
                .map(|n| by_hand(&[(0.0, 0.0)], seed * 97 + n * 13)[0])
                .collect();
            let opened = known.iter().filter(|k| k.opens_with(&path(&corners))).count();
            // A wild move may truly look like a triangle, but not often
            assert!(opened <= 1);
        }
        for junk in [vec![], vec![(1.0, 1.0)], vec![(5.0, 5.0); 50], vec![(f64::NAN, 0.0), (900.0, 1.0)]] {
            assert!(known.iter().all(|k| !k.opens_with(&junk)));
        }
    }

    #[test]
    fn poor_choices_are_refused() {
        let line = path(&[(0., 0.), (400., 20.)]);
        assert!(check(&[line]).unwrap_err().contains("too simple"));
        let tiny: Vec<_> = shapes()[0].1.iter().map(|p| (p.0 / 10.0, p.1 / 10.0)).collect();
        assert!(check(&[tiny]).unwrap_err().contains("too small"));
        let (z, m) = (shapes()[0].1.clone(), shapes()[3].1.clone());
        assert!(check(&[z.clone(), m]).unwrap_err().contains("not the same"));
        assert!(Entrance::new(&[z.clone(), z.clone()], "F9").is_err());
        assert!(Entrance::new(&[z.clone(), z.clone(), z], "Enter").is_err());
    }

    #[test]
    fn is_remembered_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Entrance::load(dir.path()).is_none());
        Entrance::remove(dir.path()).unwrap();
        let entrance = learn(&shapes()[0].1, 1).unwrap();
        entrance.save(dir.path()).unwrap();
        let again = Entrance::load(dir.path()).unwrap();
        assert!(again.opens_with(&by_hand(&shapes()[0].1, 50)));
        for broken in ["", "{}", r#"{"drawings":[],"hide_key":"F9"}"#] {
            fs::write(dir.path().join(FILE), broken).unwrap();
            assert!(Entrance::load(dir.path()).is_none());
        }
        Entrance::remove(dir.path()).unwrap();
    }
}
