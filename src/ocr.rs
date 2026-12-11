//! Reads the digits of a water meter. Runs locally, the photo never leaves the server.

use crate::db::Meter;
use image::{DynamicImage, GrayImage, RgbImage, imageops::{self, FilterType}};
use rten::Model;
use rten_tensor::{NdTensor, NdTensorView, prelude::*};
use rust_decimal::Decimal;
use std::{path::Path, sync::{Arc, Mutex}};

const HEIGHT: u32 = 48;
const STRETCH: [f32; 3] = [0.8, 1.0, 1.25];

/// Output of PP-OCRv6: class 0 is "nothing", the digits follow each other.
const CLASSES: usize = 18710;
const ZERO: usize = 33;
/// Share of image variants that must agree if there is no reading before. With one, it already rules out
/// most mistakes. Measured with examples/ocr.rs on 667 photos: 600 right m³, 22 wrong, 45 left empty.
const ENOUGH: f32 = 0.5;
/// More than this per meter and period is unusual.
const USUAL: i64 = 150;

/// The model reads one image at a time, which also limits the load of the server.
#[derive(Clone)]
pub struct Ocr {
    model: Arc<Mutex<Model>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub digits: String,
    /// How many of the image variants agree, 0 to 1.
    pub agreement: f32,
}

impl Ocr {
    pub fn load(model: &Path) -> Result<Self, String> {
        let model = Model::load_file(model).map_err(|e| e.to_string())?;
        Ok(Self { model: Arc::new(Mutex::new(model)) })
    }

    /// Reads exactly `count` digits and returns what the image variants saw, best first.
    /// Blocks for a moment, call it from a blocking thread.
    pub fn read(&self, image: &RgbImage, count: usize) -> Result<Vec<Guess>, String> {
        let grey = enhance(image);
        let mut votes: Vec<(String, f32, u32)> = vec![];
        for picture in [image, &grey] {
            for stretch in STRETCH {
                let Some((digits, score)) = exact(&self.scores(picture, stretch)?, count) else { continue };
                match votes.iter_mut().find(|v| v.0 == digits) {
                    Some(vote) => {
                        vote.1 = vote.1.max(score);
                        vote.2 += 1;
                    }
                    None => votes.push((digits, score, 1)),
                }
            }
        }
        votes.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.total_cmp(&a.1)));
        let variants = 2 * STRETCH.len();
        Ok(votes.into_iter().map(|(digits, _, n)| Guess { digits, agreement: n as f32 / variants as f32 }).collect())
    }

    /// Log probabilities per step: digits 0 to 9, then "nothing". A meter shows no other characters.
    fn scores(&self, image: &RgbImage, stretch: f32) -> Result<Vec<[f32; 11]>, String> {
        let ratio = image.width() as f32 / image.height().max(1) as f32;
        let width = ((ratio * stretch * HEIGHT as f32) as u32).clamp(HEIGHT, 960);
        let small = imageops::resize(image, width, HEIGHT, FilterType::Triangle);
        let mut data = Vec::with_capacity((3 * width * HEIGHT) as usize);
        // the model expects blue, green, red
        for channel in [2, 1, 0] {
            data.extend(small.pixels().map(|p| p[channel] as f32 / 127.5 - 1.0));
        }
        let input = NdTensor::from_data([1, 3, HEIGHT as usize, width as usize], data);
        let model = self.model.lock().map_err(|e| e.to_string())?;
        let output = model.run_one(input.view().into(), None).map_err(|e| e.to_string())?;
        let scores: NdTensorView<f32, 3> = (&output).try_into().map_err(|e| format!("{e:?}"))?;
        let [_, _, classes] = scores.shape();
        if classes != CLASSES {
            return Err(format!("unknown model with {classes} classes"));
        }
        Ok(scores
            .to_vec()
            .chunks_exact(classes)
            .map(|step| {
                let mut row = [0.0; 11];
                for (target, class) in row.iter_mut().zip((ZERO..ZERO + 10).chain([0])) {
                    *target = step[class].max(1e-6);
                }
                let sum: f32 = row.iter().sum();
                row.map(|p| (p / sum).ln())
            })
            .collect())
    }
}

const BLANK: usize = 10;

/// Most likely path that contains exactly `count` digits.
fn exact(steps: &[[f32; 11]], count: usize) -> Option<(String, f32)> {
    // state: digits so far, last symbol
    let states = (count + 1) * 11;
    let at = |n: usize, symbol: usize| n * 11 + symbol;
    let mut best = vec![f32::NEG_INFINITY; states];
    best[at(0, BLANK)] = 0.0;
    let mut origins: Vec<Vec<usize>> = Vec::with_capacity(steps.len());
    for step in steps {
        let mut next = vec![f32::NEG_INFINITY; states];
        let mut origin = vec![0; states];
        for n in 0..=count {
            for symbol in 0..11 {
                let score = best[at(n, symbol)];
                if score == f32::NEG_INFINITY {
                    continue;
                }
                for (to, p) in step.iter().enumerate() {
                    let target = if to == symbol || to == BLANK {
                        at(n, to)
                    } else if n < count {
                        at(n + 1, to)
                    } else {
                        continue;
                    };
                    if score + p > next[target] {
                        next[target] = score + p;
                        origin[target] = at(n, symbol);
                    }
                }
            }
        }
        best = next;
        origins.push(origin);
    }
    let mut state = (0..11).map(|s| at(count, s)).max_by(|a, b| best[*a].total_cmp(&best[*b]))?;
    let score = best[state];
    if score == f32::NEG_INFINITY {
        return None;
    }
    let mut digits = vec![];
    for origin in origins.iter().rev() {
        let before = origin[state];
        if before / 11 < state / 11 {
            digits.push((b'0' + (state % 11) as u8) as char);
        }
        state = before;
    }
    Some((digits.into_iter().rev().collect(), score))
}

#[derive(Debug, PartialEq)]
pub struct Suggestion {
    pub value: Decimal,
    /// Unusually high consumption, worth a second look.
    pub high: bool,
}

/// What to fill in, nothing if in doubt. `start` is the reading before.
pub fn suggest(meter: &Meter, start: Option<Decimal>, guesses: &[Guess]) -> Option<Suggestion> {
    let values = guesses.iter().filter_map(|g| {
        let digits: i64 = g.digits.parse().ok()?;
        Some((Decimal::new(digits, meter.decimals as u32), g.agreement))
    });
    let Some(start) = start else {
        return values.filter(|v| v.1 >= ENOUGH).map(|v| Suggestion { value: v.0, high: false }).next();
    };
    let usual = start + Decimal::from(USUAL);
    let mut possible = values.filter(|v| v.0 >= start);
    let first = possible.clone().find(|v| v.0 <= usual);
    first
        .map(|v| Suggestion { value: v.0, high: false })
        .or_else(|| possible.find(|v| v.1 >= ENOUGH).map(|v| Suggestion { value: v.0, high: true }))
}

/// Photo from the panel, with limits against absurd sizes.
pub fn open(data: &[u8]) -> Result<RgbImage, String> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(data), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(6000), Some(6000));
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|e| e.to_string())?;
    Ok(if image.height() > 200 { image.resize(u32::MAX, 200, FilterType::Triangle) } else { image }.to_rgb8())
}

/// Grey with full contrast, helps with dim photos and red digits.
pub fn enhance(image: &RgbImage) -> RgbImage {
    // red digits are dark in the green channel
    let green = GrayImage::from_fn(image.width(), image.height(), |x, y| image::Luma([image.get_pixel(x, y)[1]]));
    let mut histogram = [0u32; 256];
    green.pixels().for_each(|p| histogram[p[0] as usize] += 1);
    let cut = green.len() as u32 / 100;
    let edge = |values: &[usize]| {
        let mut count = 0;
        let found = values.iter().find(|v| {
            count += histogram[**v];
            count > cut
        });
        found.copied().unwrap_or(0) as f32
    };
    let up: Vec<usize> = (0..256).collect();
    let down: Vec<usize> = (0..256).rev().collect();
    let (low, high) = (edge(&up), edge(&down));
    let stretched = GrayImage::from_fn(green.width(), green.height(), |x, y| {
        let v = (green.get_pixel(x, y)[0] as f32 - low) / (high - low).max(1.0) * 255.0;
        image::Luma([v.clamp(0.0, 255.0) as u8])
    });
    DynamicImage::ImageLuma8(stretched).to_rgb8()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;

    fn meter() -> Meter {
        Meter { id: 1, room_id: Some(1), room: "Bad".into(), party: "tenant".into(), water: "cold".into(), name: String::new(), label: String::new(), suffix: String::new(), digits: 5, decimals: 3, retired: false, main: false, entity: None, main_split: None, main_id: None }
    }

    fn guess(digits: &str, agreement: f32) -> Guess {
        Guess { digits: digits.into(), agreement }
    }

    fn value(start: Option<Decimal>, guesses: &[Guess]) -> Option<(Decimal, bool)> {
        suggest(&meter(), start, guesses).map(|s| (s.value, s.high))
    }

    #[test]
    fn decimals_follow_the_meter() {
        assert_eq!(value(None, &[guess("00123456", 0.9)]), Some((dec!(123.456), false)));
    }

    #[test]
    fn doubtful_guesses_are_dropped() {
        assert_eq!(value(None, &[guess("00123456", 0.4)]), None);
        assert_eq!(value(Some(dec!(124)), &[guess("00123456", 1.0)]), None);
        assert_eq!(value(None, &[]), None);
    }

    #[test]
    fn start_reading_picks_the_possible_guess() {
        let guesses = [guess("00023456", 0.5), guess("00123456", 0.4)];
        assert_eq!(value(Some(dec!(120)), &guesses), Some((dec!(123.456), false)));
        assert_eq!(value(Some(dec!(120)), &[guess("00923456", 0.9)]), Some((dec!(923.456), true)));
    }

    #[test]
    fn path_has_exactly_the_wanted_digits() {
        let step = |symbol: usize| {
            let mut row = [(0.01f32).ln(); 11];
            row[symbol] = (0.9f32).ln();
            row
        };
        let steps = [step(1), step(1), step(BLANK), step(1), step(2), step(2)];
        assert_eq!(exact(&steps, 3).unwrap().0, "112");
        assert_eq!(exact(&steps, 2).unwrap().0, "12");
        assert_eq!(exact(&steps[..1], 3), None);
    }

    #[test]
    fn unreadable_images_are_errors() {
        assert!(open(b"nonsense").is_err());
    }

    #[test]
    fn blank_image_suggests_nothing() {
        if let Ok(ocr) = Ocr::load(Path::new("models/rec.onnx")) {
            let guesses = ocr.read(&RgbImage::from_pixel(400, 100, image::Rgb([200; 3])), 8).unwrap();
            assert_eq!(suggest(&meter(), None, &guesses), None);
        }
    }
}
