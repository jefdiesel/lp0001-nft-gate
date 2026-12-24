// SPDX-License-Identifier: MIT OR Apache-2.0
//! Portraits tooling (0.8.0).
//!
//! `cargo run --example portraits_dump -- sheet <out.png> <seed> <count>`: one contact sheet of a
//! batch (each portrait 6× with a gap), for looking at the drawings.
//!
//! `cargo run --example portraits_dump -- fixture <out.mjs>`: the stub fixture the QML stub module
//! answers from (`qml/stub_portraits.mjs`): the first 13 portraits of seed LANTERN-24 as the core
//! returns them, and the rarity table. A core unit test checks the committed file matches.

use pioneers_core::portraits;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("sheet") => sheet(&args[2], &args[3], args[4].parse().unwrap()),
        Some("fixture") => {
            std::fs::write(&args[2], portraits::stub_fixture_mjs()).unwrap();
            println!("wrote {}", args[2]);
        }
        _ => eprintln!("usage: portraits_dump sheet <out.png> <seed> <count> | fixture <out.mjs>"),
    }
}

fn sheet(out: &str, seed: &str, count: u32) {
    let (batch, last) = portraits::generate(seed, count).unwrap();
    let cols = 10usize.min(batch.len());
    let rows = batch.len().div_ceil(cols);
    let scale = 6usize;
    let gap = 6usize;
    let cell = portraits::GRID * scale;
    let w = cols * cell + (cols + 1) * gap;
    let h = rows * cell + (rows + 1) * gap;
    let mut rgb = vec![250u8; w * h * 3];
    for (i, p) in batch.iter().enumerate() {
        let (cx, cy) = (i % cols, i / cols);
        let (ox, oy) = (gap + cx * (cell + gap), gap + cy * (cell + gap));
        for y in 0..cell {
            for x in 0..cell {
                let g = ((y / scale) * portraits::GRID + x / scale) * 4;
                let o = ((oy + y) * w + ox + x) * 3;
                rgb[o..o + 3].copy_from_slice(&p.rgba[g..g + 3]);
            }
        }
    }
    let f = std::fs::File::create(out).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&rgb).unwrap();
    let sizes: Vec<usize> = batch.iter().map(|p| p.png.len()).collect();
    let total: usize = sizes.iter().sum();
    println!(
        "{} portraits of {seed:?} (last draw {last}): PNG bytes min {} max {} mean {}",
        batch.len(),
        sizes.iter().min().unwrap(),
        sizes.iter().max().unwrap(),
        total / batch.len()
    );
    for (i, p) in batch.iter().enumerate() {
        let names: Vec<&str> = p
            .picks
            .iter()
            .enumerate()
            .map(|(t, &v)| portraits::TRAITS[t].values[v].name)
            .collect();
        println!("#{} draw {} {}", i + 1, p.draw, names.join(" / "));
    }
}
