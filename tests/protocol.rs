use vsr_lite::replica::{Body, Defects, Msg, Replica, Status};
use vsr_lite::sim::{Step, World};

/// Delivers everything that was sent until nothing new comes, except to and from `down`.
fn settle(w: &mut World, down: &[usize]) {
    while let Some(m) = next(w, down) {
        assert_eq!(w.step(&Step::Deliver(m)), None);
    }
}

fn next(w: &World, down: &[usize]) -> Option<Msg> {
    let open = |m: &Msg| !down.contains(&m.from) && !down.contains(&m.to);
    w.sent.iter().find(|(m, arrived)| !arrived && open(m)).map(|(m, _)| m.clone())
}

fn world(n: usize) -> World {
    World::new(n, Defects::default())
}

#[test]
fn an_operation_is_committed_everywhere() {
    let mut w = world(3);
    for op in 1..=3 {
        w.step(&Step::Request(0, op));
    }
    settle(&mut w, &[]);
    for r in &w.replicas {
        assert_eq!((r.commit, &r.executed), (3, &vec![1, 2, 3]));
    }
}

#[test]
fn a_majority_is_enough_and_a_minority_is_not() {
    for (n, down, commit) in [(3, vec![2], 1), (3, vec![1, 2], 0), (5, vec![3, 4], 1), (5, vec![2, 3, 4], 0)] {
        let mut w = world(n);
        w.step(&Step::Request(0, 1));
        settle(&mut w, &down);
        assert_eq!(w.replicas[0].commit, commit, "{n} replicas, {down:?} down");
    }
}

#[test]
fn only_the_primary_takes_requests() {
    let mut w = world(3);
    w.step(&Step::Request(1, 1));
    assert!(w.sent.is_empty() && w.replicas[1].log.is_empty());
}

/// What a replica says when this message arrives.
fn hear(r: &mut Replica, from: usize, view: u8, body: Body) -> Vec<Body> {
    let mut out = vec![];
    r.receive(&Msg { from, to: r.id, view, body }, &mut out);
    out.into_iter().map(|m| m.body).collect()
}

/// Replica 0 of so many as the primary of view 0 with two operations.
fn primary_with_two(n: usize) -> Replica {
    let mut r = Replica::new(0, n, Defects::default());
    r.request(1, &mut vec![]);
    r.request(2, &mut vec![]);
    r
}

#[test]
fn an_acknowledgement_that_comes_late_takes_nothing_back() {
    let mut r = primary_with_two(5);
    for (from, n) in [(1, 2), (1, 1), (2, 2)] {
        hear(&mut r, from, 0, Body::PrepareOk { n });
    }
    assert_eq!(r.commit, 2);
}

/// Replica 0 leads view 0 and then view 5. What it was told in view 0 says nothing about view 5.
#[test]
fn acknowledgements_of_an_earlier_view_do_not_count() {
    for heard_in_time in [true, false] {
        let mut r = primary_with_two(5);
        let old = Body::PrepareOk { n: 2 };
        if heard_in_time {
            hear(&mut r, 1, 0, old.clone());
        }
        for from in [1, 2] {
            hear(&mut r, from, 5, Body::StartViewChange);
            hear(&mut r, from, 5, Body::DoViewChange { log: vec![], last_normal: 0, commit: 0 });
        }
        assert!(r.is_primary() && r.view == 5 && r.log == [1, 2]);
        if !heard_in_time {
            hear(&mut r, 1, 0, old);
        }
        hear(&mut r, 2, 5, Body::PrepareOk { n: 2 });
        assert_eq!(r.commit, 0, "heard in time: {heard_in_time}");
        hear(&mut r, 3, 5, Body::PrepareOk { n: 2 });
        assert_eq!(r.commit, 2);
    }
}

#[test]
fn a_view_change_needs_f_others() {
    let mut r = Replica::new(2, 5, Defects::default());
    let is_vote = |b: &Body| matches!(b, Body::DoViewChange { .. });
    assert!(!hear(&mut r, 3, 1, Body::StartViewChange).iter().any(is_vote));
    assert!(!hear(&mut r, 3, 1, Body::StartViewChange).iter().any(is_vote));
    assert!(hear(&mut r, 4, 1, Body::StartViewChange).iter().any(is_vote));
}

#[test]
fn a_commit_number_beyond_the_log_shows_that_something_is_missing() {
    let mut r = Replica::new(1, 3, Defects::default());
    assert_eq!(hear(&mut r, 0, 0, Body::Commit { commit: 1 }), [Body::GetState { after: 0 }]);
    let state = Body::NewState { after: 0, ops: vec![1, 2], commit: 1 };
    assert_eq!(hear(&mut r, 0, 0, state), [Body::PrepareOk { n: 2 }]);
    assert_eq!(r.executed, [1]);
}

/// Operation 1 is committed, but only replica 2 knows that. Operation 2 is in the log of 2 alone.
#[test]
fn a_new_primary_learns_and_finishes_what_the_old_one_began() {
    let mut r = Replica::new(1, 3, Defects::default());
    hear(&mut r, 0, 0, Body::Prepare { op: 1, n: 1, commit: 0 });
    hear(&mut r, 2, 1, Body::StartViewChange);
    let vote = Body::DoViewChange { log: vec![1, 2], last_normal: 0, commit: 1 };
    let start = Body::StartView { log: vec![1, 2], commit: 1 };
    assert_eq!(hear(&mut r, 2, 1, vote), [start.clone(), start.clone()]);
    assert_eq!(r.executed, [1]);

    let mut backup = Replica::new(0, 3, Defects::default());
    let answer = hear(&mut backup, 1, 1, start).remove(0);
    assert_eq!(answer, Body::PrepareOk { n: 2 });
    hear(&mut r, 0, 1, answer);
    assert_eq!(r.executed, [1, 2]);
}

#[test]
fn a_new_primary_keeps_what_was_committed_and_goes_on() {
    let mut w = world(3);
    w.step(&Step::Request(0, 1));
    settle(&mut w, &[]);
    w.step(&Step::Request(0, 2)); // reaches nobody
    w.step(&Step::Timeout(1));
    settle(&mut w, &[0]);
    assert!(w.replicas[1].is_primary());
    assert_eq!((w.replicas[1].view, &w.replicas[1].log), (1, &vec![1]));
    w.step(&Step::Request(1, 3));
    settle(&mut w, &[0]);
    assert_eq!(w.replicas[2].executed, [1, 3]);

    // The old primary comes back. It drops operation 2, which nobody was promised.
    w.step(&Step::Request(1, 4));
    settle(&mut w, &[]);
    for r in &w.replicas {
        assert_eq!((r.view, r.status, &r.executed), (1, Status::Normal, &vec![1, 3, 4]));
    }
}

#[test]
fn a_replica_that_missed_messages_asks_for_them() {
    let mut w = world(3);
    w.step(&Step::Request(0, 1));
    settle(&mut w, &[2]);
    assert!(w.sent.iter().any(|(m, _)| m.to == 2));
    w.sent.retain(|(m, _)| m.to != 2);
    w.step(&Step::Request(0, 2));
    settle(&mut w, &[]);
    assert_eq!(w.replicas[2].executed, [1, 2]);
}
