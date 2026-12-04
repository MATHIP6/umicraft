// SPDX-License-Identifier: MIT OR Apache-2.0

//! The line build of the WorldEdit CUI mod for a large polygon. It runs when
//! the selection changes, not every frame.

use criterion::{criterion_group, criterion_main, Criterion};
use umicraft_game::worldedit_cui::{parse, segments, Selection};

fn polygon(points: usize) -> Selection {
    let mut selection = Selection::None;
    let mut send = |text: String| {
        selection.apply(parse(text.as_bytes()).expect("a valid message"));
    };
    send("s|polygon2d".to_string());
    send("mm|0|255".to_string());
    for i in 0..points {
        let angle = std::f64::consts::TAU * i as f64 / points as f64;
        let (x, z) = (500.0 * angle.cos(), 500.0 * angle.sin());
        send(format!("p2|{i}|{x:.0}|{z:.0}|0"));
    }
    selection
}

fn lines(c: &mut Criterion) {
    let large = polygon(1024);
    c.bench_function("worldedit_cui_lines_polygon_1024", |b| {
        b.iter(|| segments(std::hint::black_box(&large), Some(1.0)));
    });
}

criterion_group!(benches, lines);
criterion_main!(benches);
