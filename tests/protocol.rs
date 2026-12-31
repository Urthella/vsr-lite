use vsr_lite::replica::{Body, Defects, Msg, Replica, Status};
use vsr_lite::sim::{Step, Violation, World, replay, shrink, two_forget};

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

#[test]
fn a_promise_that_is_not_on_disk_loses_an_operation() {
    let forget = Defects::with("forget_view").unwrap();
    let steps = two_forget();
    assert_eq!(replay(&steps, forget, 3), Some(Violation::Lost { op: 1, view: 1 }));
    assert_eq!(replay(&steps, Defects::default(), 3), None);
    assert_eq!(shrink(steps.clone(), forget, 3), steps, "every step is needed");
}

/// It promised to go to view 1. It does not come back before the others are there.
#[test]
fn a_replica_keeps_its_promise_after_a_crash() {
    let mut w = world(3);
    w.step(&Step::Timeout(2));
    let promise = w.sent.clone();
    w.sent.clear();
    w.step(&Step::Crash(2));
    settle(&mut w, &[]);
    assert_eq!(w.replicas[2].status, Status::Recovering);
    w.sent.extend(promise);
    settle(&mut w, &[]);
    w.step(&Step::Crash(2));
    settle(&mut w, &[]);
    assert_eq!((w.replicas[2].view, w.replicas[2].status), (1, Status::Normal));
}

#[test]
fn a_replica_that_crashed_gets_everything_back() {
    let mut w = world(3);
    w.step(&Step::Request(0, 1));
    settle(&mut w, &[]);
    w.step(&Step::Crash(2));
    assert!(w.replicas[2].executed.is_empty());
    w.step(&Step::Crash(1)); // Not while 2 knows nothing.
    assert_eq!(w.replicas[1].status, Status::Normal);
    w.step(&Step::Request(0, 2));
    settle(&mut w, &[]);
    assert_eq!((w.replicas[2].status, &w.replicas[2].executed), (Status::Normal, &vec![1, 2]));
}

/// A primary that crashed cannot answer for its own view, so the others have to start a new one.
#[test]
fn a_primary_that_crashed_comes_back_in_the_next_view() {
    let mut w = world(3);
    w.step(&Step::Request(0, 1));
    settle(&mut w, &[]);
    w.step(&Step::Crash(0));
    settle(&mut w, &[]);
    assert_eq!(w.replicas[0].status, Status::Recovering);
    w.step(&Step::Timeout(1));
    settle(&mut w, &[0]);
    w.step(&Step::Crash(0));
    settle(&mut w, &[]);
    assert_eq!((w.replicas[0].view, w.replicas[0].status, &w.replicas[0].executed), (1, Status::Normal, &vec![1]));
}

#[test]
fn a_recovery_answer_that_comes_twice_counts_once() {
    let mut r = Replica::new(2, 3, Defects::default());
    r.restart(&mut vec![]);
    let of_primary = Body::RecoveryResponse { crash: 1, state: Some((vec![1], 1)) };
    hear(&mut r, 0, 0, of_primary.clone());
    hear(&mut r, 0, 0, of_primary);
    assert_eq!(r.status, Status::Recovering);
    hear(&mut r, 1, 0, Body::RecoveryResponse { crash: 1, state: None });
    assert_eq!((r.status, &r.executed), (Status::Normal, &vec![1]));
}

#[test]
fn a_replica_that_changes_the_view_does_not_answer_a_recovery() {
    let mut r = Replica::new(1, 3, Defects::default());
    assert_eq!(hear(&mut r, 2, 0, Body::Recovery { crash: 1 }).len(), 1);
    r.timeout(&mut vec![]);
    assert_eq!(hear(&mut r, 2, 0, Body::Recovery { crash: 1 }), []);
}

/// The old view commits after the new one has begun: that is a loss too.
#[test]
fn a_loss_is_seen_when_the_last_acknowledgement_comes_late() {
    let mut steps = two_forget();
    let acknowledgement = steps.remove(14);
    steps.push(acknowledgement);
    let forget = Defects::with("forget_view").unwrap();
    assert_eq!(replay(&steps, forget, 3), Some(Violation::Lost { op: 1, view: 1 }));
    assert_eq!(replay(&steps, Defects::default(), 3), None);
}
