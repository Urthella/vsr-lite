use vsr_lite::replica::{Defects, NAMES};
use vsr_lite::sim::{Bounds, SMALL, Violation, replay, search, shortest, walk};

#[test]
fn the_repaired_protocol_keeps_its_promises() {
    assert_eq!(search(300_000, Defects::default(), SMALL), []);
}

#[test]
fn also_with_five_replicas() {
    let five = Bounds { replicas: 5, steps: 160, ..SMALL };
    assert_eq!(search(50_000, Defects::default(), five), []);
}

/// A search in which nothing happens finds nothing either.
#[test]
fn the_schedules_are_eventful() {
    let (mut committed, mut later, mut transfers) = (0, 0, 0);
    for seed in 0..10_000 {
        let (steps, _, w) = walk(seed, Defects::default(), SMALL);
        committed += w.committed.len();
        later += w.committed.iter().filter(|(_, view)| *view > 0).count();
        transfers += steps.iter().filter(|s| s.to_string().contains("NewState")).count();
    }
    assert!(committed > 15_000, "{committed} operations committed");
    assert!(later > 5_000, "{later} of them after a view change");
    assert!(transfers > 5_000, "{transfers} answers with state");
}

/// Each defect is enough to break a promise, and it is the defect that does: the same schedule is
/// harmless without it.
#[test]
fn every_defect_breaks_a_promise_by_itself() {
    for defect in NAMES {
        let defects = Defects::with(defect).unwrap();
        let found = search(200_000, defects, SMALL);
        let steps = shortest(&found, 20, defects, SMALL).unwrap_or_else(|| panic!("nothing found for {defect}"));
        let violation = replay(&steps, defects, 3).unwrap();
        assert!(steps.len() < 30, "{defect}: {} steps", steps.len());
        assert_eq!(replay(&steps, Defects::default(), 3), None, "{defect}");
        assert_eq!(defect == "commit_backwards", matches!(violation, Violation::Twice { .. }), "{defect}: {violation}");
        for i in 0..steps.len() {
            let fewer = [&steps[..i], &steps[i + 1..]].concat();
            assert_eq!(replay(&fewer, defects, 3), None, "{defect}: step {} is not needed", i + 1);
        }
    }
}

#[test]
fn every_kind_of_broken_promise_is_seen() {
    let defects = Defects::with("view_first").unwrap();
    let kinds: Vec<Violation> =
        search(200_000, defects, SMALL).iter().filter_map(|&s| walk(s, defects, SMALL).1).collect();
    assert!(kinds.iter().any(|v| matches!(v, Violation::Lost { .. })));
    assert!(kinds.iter().any(|v| matches!(v, Violation::Diverged { .. })));
}

#[test]
fn a_seed_is_one_schedule() {
    assert_eq!(walk(7, Defects::ALL, SMALL).0, walk(7, Defects::ALL, SMALL).0);
    assert!(Defects::with("nothing").is_none());
}
