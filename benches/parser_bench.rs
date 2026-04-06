use criterion::{criterion_group, criterion_main, Criterion};
use rok::*;
use std::hint::black_box;
use std::path::Path;

fn bench_analyze_file(c: &mut Criterion) {
    let path = Path::new("src/lib.rs");
    let languages = load_languages(None);
    let lang = detect_language(path, &languages).unwrap();

    c.bench_function("analyze_lib_rs", |b| {
        b.iter(|| {
            analyze_file(black_box(path), black_box(&lang)).unwrap();
        })
    });
}

criterion_group!(benches, bench_analyze_file);
criterion_main!(benches);
