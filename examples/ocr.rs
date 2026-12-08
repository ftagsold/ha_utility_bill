//! Hit rate on labelled photos: cargo run --release --example ocr testdata/toloka/cropped
//! File names carry the reading: id_1_value_122_269.jpg is 122.269 m³.

use ha_utility_bill::ocr::Ocr;
use std::{env, fs, path::Path};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ocr = Ocr::load(Path::new("models/rec.onnx"))?;
    let mut files: Vec<_> = fs::read_dir(env::args().nth(1).ok_or("folder?")?)?.map(|e| e.unwrap().path()).collect();
    files.sort();
    let started = std::time::Instant::now();
    for f in &files {
        let name = f.file_stem().unwrap().to_str().unwrap();
        let value = name.split("_value_").nth(1).unwrap();
        let (whole, part) = value.split_once('_').unwrap_or((value, "0"));
        let image = image::open(f)?.to_rgb8();
        let guesses: Vec<_> = ocr.read(&image, 8)?.iter().map(|g| format!("{}:{:.2}", g.digits, g.agreement)).collect();
        println!("{whole}\t{part:0<3}\t{:.1}\t{}", image.width() as f32 / image.height() as f32, guesses.join(" "));
    }
    eprintln!("{:?} per photo", started.elapsed() / files.len() as u32);
    Ok(())
}
