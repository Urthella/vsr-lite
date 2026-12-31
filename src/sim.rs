//! Many replicas, and a network that loses, repeats and reorders messages.

use crate::replica::{Body, Defects, Msg, Op, Replica, Status};
use crate::rng::Rng;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// A client sends this operation to a replica.
    Request(usize, Op),
    /// A replica no longer waits for its primary.
    Timeout(usize),
    /// A replica crashes and starts again.
    Crash(usize),
    /// A message that was sent at some time arrives, perhaps again.
    Deliver(Msg),
}

impl Step {
    /// The replica that does something.
    pub fn replica(&self) -> usize {
        match self {
            Step::Request(id, _) | Step::Timeout(id) | Step::Crash(id) => *id,
            Step::Deliver(m) => m.to,
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Step::Request(id, op) => write!(f, "a client asks {id} for operation {op}"),
            Step::Timeout(id) => write!(f, "{id} gives up on its primary"),
            Step::Crash(id) => write!(f, "{id} crashes and starts again"),
            Step::Deliver(m) => m.fmt(f),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Violation {
    /// A new primary does not have an operation that an earlier view committed.
    Lost { op: Op, view: u8 },
    /// Two replicas executed different operations as the same number.
    Diverged { replica: usize, n: usize },
    /// A replica executed an operation again.
    Twice { replica: usize, op: Op },
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Violation::Lost { op, view } => {
                write!(f, "operation {op} was committed, and the primary of view {view} does not have it")
            }
            Violation::Diverged { replica, n } => {
                write!(f, "replica {replica} executed another operation as number {n} than the others")
            }
            Violation::Twice { replica, op } => write!(f, "replica {replica} executed operation {op} twice"),
        }
    }
}

pub struct World {
    pub replicas: Vec<Replica>,
    /// Every message that was ever sent, and whether it arrived. Losing one is never picking it.
    pub sent: Vec<(Msg, bool)>,
    /// The operations that some replica executed first as number 1, 2, …, and in which view.
    pub committed: Vec<(Op, u8)>,
}

impl World {
    pub fn new(n: usize, defects: Defects) -> Self {
        World { replicas: (0..n).map(|id| Replica::new(id, n, defects)).collect(), sent: vec![], committed: vec![] }
    }

    /// Does one step. A step that is not possible now does nothing.
    pub fn step(&mut self, step: &Step) -> Option<Violation> {
        let mut out = vec![];
        let id = step.replica();
        // The protocol needs a majority that knows something.
        let down = |r: &&Replica| r.status == Status::Recovering && r.id != id;
        let too_many = self.replicas.iter().filter(down).count() >= self.replicas.len() / 2;
        let r = &mut self.replicas[id];
        let executed = r.executed.len();
        match step {
            Step::Request(_, op) => r.request(*op, &mut out),
            Step::Timeout(_) => r.timeout(&mut out),
            Step::Crash(_) if too_many => return None,
            Step::Crash(_) => r.restart(&mut out),
            Step::Deliver(m) => {
                let sent = self.sent.iter_mut().find(|(s, _)| s == m)?;
                sent.1 = true;
                r.receive(m, &mut out);
            }
        }
        for m in out {
            match self.sent.iter_mut().find(|(s, _)| *s == m) {
                Some(sent) => sent.1 = false,
                None => self.sent.push((m, false)),
            }
        }

        let r = &self.replicas[id];
        for (i, &op) in r.executed.iter().enumerate().skip(executed.min(r.executed.len())) {
            if r.executed[..i].contains(&op) {
                return Some(Violation::Twice { replica: id, op });
            }
            match self.committed.get(i) {
                None => self.committed.push((op, r.view)),
                Some(&(first, _)) if first != op => return Some(Violation::Diverged { replica: id, n: i + 1 }),
                _ => {}
            }
        }
        // Every time, and not only for a new primary: the last acknowledgement may come after it.
        for p in self.replicas.iter().filter(|r| r.is_primary()) {
            let lost = self.committed.iter().enumerate().find(|(i, (op, v))| *v < p.view && p.log.get(*i) != Some(op));
            if let Some((_, &(op, _))) = lost {
                return Some(Violation::Lost { op, view: p.view });
            }
        }
        None
    }
}

/// How large a schedule may become.
#[derive(Clone, Copy)]
pub struct Bounds {
    pub replicas: usize,
    pub ops: Op,
    pub views: u8,
    pub steps: usize,
    pub crashes: u8,
}

pub const SMALL: Bounds = Bounds { replicas: 3, ops: 4, views: 5, steps: 80, crashes: 0 };
pub const CRASHES: Bounds = Bounds { crashes: 2, ..SMALL };

/// One random schedule: the steps that were done, how it ended, and the world after it.
pub fn walk(seed: u64, defects: Defects, b: Bounds) -> (Vec<Step>, Option<Violation>, World) {
    let mut rng = Rng(seed);
    let mut world = World::new(b.replicas, defects);
    let (mut steps, mut op) = (vec![], 0);
    // Some schedules are calm and some are not.
    let hurry = 0.01 + 0.1 * rng.unit();
    let again = 0.2 * rng.unit();
    for _ in 0..b.steps {
        let primary = world.replicas.iter().filter(|r| r.is_primary()).map(|r| r.id).nth(rng.below(2));
        let step = if let Some(primary) = primary.filter(|_| op < b.ops && rng.unit() < 0.1) {
            op += 1;
            Step::Request(primary, op)
        } else if world.replicas.iter().map(|r| r.crash).sum::<u8>() < b.crashes && rng.unit() < 0.04 {
            Step::Crash(rng.below(b.replicas))
        } else if rng.unit() < hurry {
            let id = rng.below(b.replicas);
            if world.replicas[id].view >= b.views {
                continue;
            }
            Step::Timeout(id)
        } else {
            let old = rng.unit() < again;
            let of: Vec<&Msg> = world.sent.iter().filter(|(_, arrived)| *arrived == old).map(|(m, _)| m).collect();
            if of.is_empty() {
                continue;
            }
            Step::Deliver(of[rng.below(of.len())].clone())
        };
        let violation = world.step(&step);
        steps.push(step);
        if violation.is_some() {
            return (steps, violation, world);
        }
    }
    (steps, None, world)
}

/// The seeds below `n` whose schedule breaks a promise. Uses four threads.
pub fn search(n: u64, defects: Defects, b: Bounds) -> Vec<u64> {
    let mut found: Vec<u64> = std::thread::scope(|s| {
        let part = |k| s.spawn(move || (k..n).step_by(4).filter(|&seed| walk(seed, defects, b).1.is_some()).collect());
        let parts: Vec<std::thread::ScopedJoinHandle<Vec<u64>>> = (0..4).map(part).collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    found.sort_unstable();
    found
}

/// The shortest schedule that breaks a promise, of what is left of the first `n` that were found.
pub fn shortest(seeds: &[u64], n: usize, defects: Defects, b: Bounds) -> Option<Vec<Step>> {
    seeds.iter().take(n).map(|&seed| shrink(walk(seed, defects, b).0, defects, b.replicas)).min_by_key(|s| s.len())
}

/// A schedule in which two replicas crash, one after the other, and forget that they promised to leave
/// view 0. The random search does not meet it: many messages have to be late at the right moment.
pub fn two_forget() -> Vec<Step> {
    let say = |from, to, view, body| Step::Deliver(Msg { from, to, view, body });
    let answer = |crash, primary: bool| Body::RecoveryResponse { crash, state: primary.then(|| (vec![], 0)) };
    let promise = Body::DoViewChange { log: vec![], last_normal: 0, commit: 0 };
    vec![
        Step::Timeout(1),
        Step::Crash(1),
        say(1, 0, 0, Body::Recovery { crash: 1 }),
        say(1, 2, 0, Body::Recovery { crash: 1 }),
        say(0, 1, 0, answer(1, true)),
        say(2, 1, 0, answer(1, false)),
        say(1, 2, 1, Body::StartViewChange),
        Step::Crash(2),
        say(2, 0, 0, Body::Recovery { crash: 1 }),
        say(2, 1, 0, Body::Recovery { crash: 1 }),
        say(0, 2, 0, answer(1, true)),
        say(1, 2, 0, answer(1, false)),
        Step::Request(0, 1),
        say(0, 2, 0, Body::Prepare { op: 1, n: 1, commit: 0 }),
        say(2, 0, 0, Body::PrepareOk { n: 1 }),
        say(2, 1, 1, Body::StartViewChange),
        say(2, 1, 1, promise),
    ]
}

/// Does the steps from the start again.
pub fn replay(steps: &[Step], defects: Defects, replicas: usize) -> Option<Violation> {
    let mut world = World::new(replicas, defects);
    steps.iter().find_map(|s| world.step(s))
}

/// Leaves out steps for as long as the schedule still ends in some violation.
pub fn shrink(mut steps: Vec<Step>, defects: Defects, replicas: usize) -> Vec<Step> {
    loop {
        let before = steps.len();
        let mut i = 0;
        while i < steps.len() {
            let mut fewer = steps.clone();
            fewer.remove(i);
            if replay(&fewer, defects, replicas).is_some() { steps = fewer } else { i += 1 }
        }
        if steps.len() == before {
            return steps;
        }
    }
}
