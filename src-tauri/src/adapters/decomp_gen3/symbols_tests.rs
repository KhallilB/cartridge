use super::*;

fn symbols(text: &str) -> Symbols {
    let mut all = Symbols::default();
    all.add(&CSource::scan("a.h", text).expect("scan"));
    all
}

#[test]
fn a_header_that_never_closes_its_lists_does_not_take_long() {
    for part in ["enum ", "enum{", "enum{A=(", "enum{A,"] {
        let text = part.repeat(240_000 / part.len());
        let started = std::time::Instant::now();
        symbols(&text);
        let took = started.elapsed();
        assert!(took < std::time::Duration::from_secs(2), "{part}: {took:?}");
    }
}
