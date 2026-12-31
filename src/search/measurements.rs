use super::{Arc, Cache, Show, matches_scoped};
use std::{hint::black_box, time::Instant};
#[test]
fn snapshot_changes_reorders_and_undo_never_reuse_a_stale_hit() {
    let a = Arc::new(Show::new("North", &[("Intro", "Alpha"), ("End", "Beta")]));
    let b = Arc::new(Show::new("South", &[("Start", "Beta")]));
    let c = Arc::new(Show::new("South", &[("Start", "Updated")]));
    let mut cache = Cache::default();
    for (shows, want) in [
        ([a.clone(), b.clone()], vec![(0, 1), (1, 0)]),
        ([b.clone(), a.clone()], vec![(0, 0), (1, 1)]),
        ([c, a.clone()], vec![(1, 1)]),
        ([a, b], vec![(0, 1), (1, 0)]),
    ] {
        assert_eq!(matches_scoped(&shows, "beta", None, &mut cache), want);
    }
}
#[test]
#[ignore = "release benchmark, run explicitly"]
fn search_benchmark() {
    let mut shows = vec![];
    let slides = [
        (
            "Opening",
            "Our doors are open to everyone in this room. Welcome to the morning service.",
        ),
        (
            "Chorus",
            "Together we meet at the table and share our stories.",
        ),
        ("Bridge", "Hope in the morning, light in the evening."),
    ]
    .repeat(8);
    for i in 0..100 {
        let mut s = Show::new(&format!("Rehearsal {i}"), &slides);
        let refs = s.order().clone();
        s.order().extend(refs);
        s.compile().unwrap();
        shows.push(Arc::new(s));
    }
    let queries = [
        "even",
        "eveni",
        "evening",
        "evening hope",
        "morning together",
        "table stories",
    ];
    let pass = |cold: bool| {
        let mut cache = if cold {
            Cache::disabled()
        } else {
            Cache::default()
        };
        let mut sum = 0;
        for q in queries {
            let hits = matches_scoped(black_box(&shows), black_box(q), None, &mut cache);
            sum += hits.len();
        }
        black_box(sum)
    };
    let mut cold = [0u128; 15];
    let mut warm = cold;
    for i in 0..15 {
        let mut test = |reset: bool| {
            let begin = Instant::now();
            let n = pass(reset);
            (if reset { &mut cold } else { &mut warm })[i] = begin.elapsed().as_micros();
            n
        };
        assert_eq!(test(i % 2 == 0), test(i % 2 == 1));
    }
    cold.sort();
    warm.sort();
    eprintln!(
        "Search benchmark, 100 shows, 6 queries, median of 15. Uncached {} us, reuse {} us",
        cold[7], warm[7]
    );
}
