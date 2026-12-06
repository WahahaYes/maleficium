use super::*;

#[test]
fn every_pattern_compiles() {
    for (name, pattern) in ALL {
        assert!(
            std::panic::catch_unwind(|| LazyLock::force(pattern)).is_ok(),
            "{name} does not compile"
        );
    }
}
