//! Standalone optimized harness for the same Rust blur code used by GPUI.
//! rustc --edition 2024 --test -O src/filters/benchmark.rs -o /tmp/blur-bench
//! /tmp/blur-bench --include-ignored --nocapture --test-threads=1
#[cfg(test)]
mod blur;
