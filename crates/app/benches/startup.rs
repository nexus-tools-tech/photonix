use criterion::{black_box, criterion_group, criterion_main, Criterion};
use photonix_app::prepare_startup;

fn startup_init(c: &mut Criterion) {
    c.bench_function("app_prepare_startup", |b| {
        b.iter(|| {
            let (settings, theme) = prepare_startup();
            black_box((settings.locale.clone(), theme))
        });
    });
}

criterion_group!(benches, startup_init);
criterion_main!(benches);
