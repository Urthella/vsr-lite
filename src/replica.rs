//! One replica, as in "Viewstamped Replication Revisited" (Liskov and Cowling, 2012).

use std::fmt;

/// A request of a client. Every one is different.
pub type Op = u8;

/// Where the paper is wrong or leaves something open. `false` is the repaired protocol. The names are
/// ours; the defects are those that Jack Vanlightly describes, except `any_new_state`, which is close to one,
/// and `forget_view`, which is from Michael, Ports, Sharma and Szekeres (2017).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Defects {
    /// A replica that learns of a later view removes the operations after its commit number from its
    /// log, and then asks for state. Repaired: they stay until the answer is here.
    pub truncate_first: bool,
    /// It takes the new view number when it asks. Repaired: together with the new log.
    pub view_first: bool,
    /// It takes any StartView of its view or a later one. Repaired: not for a view that it was in.
    pub any_start_view: bool,
    /// It takes any NewState of its view or a later one. Repaired: only the one that it waits for.
    pub any_new_state: bool,
    /// It takes the commit number of a StartView also if that is lower. Repaired: never backwards.
    pub commit_backwards: bool,
    /// A new primary counts DoViewChange messages of earlier views. Repaired: only of this view.
    pub old_votes: bool,
    /// A replica that lost everything takes part again in the latest view that the others know, even if
    /// it promised to leave that view. Repaired: it writes the promise to disk before it makes it.
    pub forget_view: bool,
}

impl Defects {
    /// All of them at once.
    pub const ALL: Defects = Defects {
        truncate_first: true,
        view_first: true,
        any_start_view: true,
        any_new_state: true,
        commit_backwards: true,
        old_votes: true,
        forget_view: true,
    };

    /// The repaired protocol with one defect back in it, by name.
    pub fn with(defect: &str) -> Option<Defects> {
        let mut p = Defects::default();
        *match defect {
            "truncate_first" => &mut p.truncate_first,
            "view_first" => &mut p.view_first,
            "any_start_view" => &mut p.any_start_view,
            "any_new_state" => &mut p.any_new_state,
            "commit_backwards" => &mut p.commit_backwards,
            "old_votes" => &mut p.old_votes,
            "forget_view" => &mut p.forget_view,
            _ => return None,
        } = true;
        Some(p)
    }
}

pub const NAMES: [&str; 7] =
    ["truncate_first", "view_first", "any_start_view", "any_new_state", "commit_backwards", "old_votes", "forget_view"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Normal,
    ViewChange,
    /// Waits for what this view has after these operations.
    Transfer {
        view: u8,
        after: usize,
    },
    /// Lost everything but its disk, and waits for the others to say what happened.
    Recovering,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// `op` is number `n` in the log.
    Prepare {
        op: Op,
        n: usize,
        commit: usize,
    },
    /// The sender has everything up to `n`.
    PrepareOk {
        n: usize,
    },
    Commit {
        commit: usize,
    },
    StartViewChange,
    DoViewChange {
        log: Vec<Op>,
        last_normal: u8,
        commit: usize,
    },
    StartView {
        log: Vec<Op>,
        commit: usize,
    },
    GetState {
        after: usize,
    },
    NewState {
        after: usize,
        ops: Vec<Op>,
        commit: usize,
    },
    /// The sender crashed for the `crash`th time.
    Recovery {
        crash: u8,
    },
    /// The log and the commit number, if the sender is the primary.
    RecoveryResponse {
        crash: u8,
        state: Option<(Vec<Op>, usize)>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub from: usize,
    pub to: usize,
    pub view: u8,
    pub body: Body,
}

impl fmt::Display for Msg {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} -> {}, view {}: ", self.from, self.to, self.view)?;
        match &self.body {
            Body::Prepare { op, n, commit } => write!(f, "Prepare operation {op} as number {n}, {commit} committed"),
            Body::PrepareOk { n } => write!(f, "PrepareOk up to {n}"),
            Body::Commit { commit } => write!(f, "Commit, {commit} committed"),
            Body::StartViewChange => write!(f, "StartViewChange"),
            Body::DoViewChange { log, last_normal, commit } => {
                write!(f, "DoViewChange with log {log:?} of view {last_normal}, {commit} committed")
            }
            Body::StartView { log, commit } => write!(f, "StartView with log {log:?}, {commit} committed"),
            Body::GetState { after } => write!(f, "GetState after {after}"),
            Body::NewState { after, ops, commit } => {
                write!(f, "NewState with {ops:?} after {after}, {commit} committed")
            }
            Body::Recovery { crash } => write!(f, "Recovery after crash {crash}"),
            Body::RecoveryResponse { crash, state: None } => write!(f, "RecoveryResponse for crash {crash}"),
            Body::RecoveryResponse { crash, state: Some((log, commit)) } => {
                write!(f, "RecoveryResponse for crash {crash} with log {log:?}, {commit} committed")
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Vote {
    from: usize,
    view: u8,
    log: Vec<Op>,
    last_normal: u8,
    commit: usize,
}

#[derive(Clone, Debug)]
struct Answer {
    from: usize,
    view: u8,
    /// Of the primary.
    state: Option<(Vec<Op>, usize)>,
}

#[derive(Clone, Debug)]
pub struct Replica {
    pub id: usize,
    pub view: u8,
    pub status: Status,
    /// The last view in which the status was normal.
    last_normal: u8,
    pub log: Vec<Op>,
    pub commit: usize,
    /// What was given to the service, in order.
    pub executed: Vec<Op>,
    n: usize,
    defects: Defects,
    acked: Vec<usize>,
    view_changes: Vec<bool>,
    votes: Vec<Vote>,
    /// How often it crashed. This is on disk.
    pub crash: u8,
    /// The last view that it started to change to. This is on disk.
    promised: u8,
    /// To the last Recovery.
    answers: Vec<Answer>,
}

impl Replica {
    pub fn new(id: usize, n: usize, defects: Defects) -> Self {
        Replica {
            id,
            view: 0,
            status: Status::Normal,
            last_normal: 0,
            log: vec![],
            commit: 0,
            executed: vec![],
            n,
            defects,
            acked: vec![0; n],
            view_changes: vec![false; n],
            votes: vec![],
            crash: 0,
            promised: 0,
            answers: vec![],
        }
    }

    pub fn is_primary(&self) -> bool {
        self.status == Status::Normal && self.primary(self.view) == self.id
    }

    /// A client asks this replica. Only a primary answers.
    pub fn request(&mut self, op: Op, out: &mut Vec<Msg>) {
        if self.is_primary() {
            self.log.push(op);
            let (n, commit) = (self.log.len(), self.commit);
            self.to_others(Body::Prepare { op, n, commit }, out);
        }
    }

    /// Nothing was heard of the primary for too long.
    pub fn timeout(&mut self, out: &mut Vec<Msg>) {
        if self.status != Status::Recovering {
            self.change_view(self.view + 1, out);
        }
    }

    /// Loses all but the disk, starts again, and asks the others.
    pub fn restart(&mut self, out: &mut Vec<Msg>) {
        let (crash, promised) = (self.crash + 1, self.promised);
        let new = Replica::new(self.id, self.n, self.defects);
        *self = Replica { status: Status::Recovering, crash, promised, ..new };
        self.to_others(Body::Recovery { crash }, out);
    }

    pub fn receive(&mut self, m: &Msg, out: &mut Vec<Msg>) {
        if self.status == Status::Recovering {
            if let Body::RecoveryResponse { crash, state } = &m.body
                && *crash == self.crash
            {
                self.answer(Answer { from: m.from, view: m.view, state: state.clone() });
            }
            return;
        }
        match &m.body {
            Body::Prepare { op, n, commit } => {
                if !self.follows(m, *n - 1, out) {
                    return;
                }
                if *n == self.log.len() + 1 {
                    self.log.push(*op);
                }
                self.send(m.from, Body::PrepareOk { n: self.log.len() }, out);
                self.commit_to(*commit);
            }
            Body::PrepareOk { n } => {
                if m.view != self.view || !self.is_primary() {
                    return;
                }
                self.acked[m.from] = self.acked[m.from].max(*n);
                let mut acked = self.acked.clone();
                acked.sort_unstable_by(|a, b| b.cmp(a));
                let commit = acked[self.f() - 1];
                if commit > self.commit {
                    self.commit_to(commit);
                    self.to_others(Body::Commit { commit }, out);
                }
            }
            Body::Commit { commit } => {
                if self.follows(m, *commit, out) {
                    self.commit_to(*commit);
                }
            }
            Body::StartViewChange => {
                if m.view > self.view {
                    self.change_view(m.view, out);
                }
                if m.view == self.view && self.status == Status::ViewChange {
                    self.count_view_change(m.from, out);
                }
            }
            Body::DoViewChange { log, last_normal, commit } => {
                if m.view > self.view {
                    self.change_view(m.view, out);
                }
                if m.view == self.view && self.status == Status::ViewChange {
                    let (log, last_normal, commit) = (log.clone(), *last_normal, *commit);
                    self.vote(Vote { from: m.from, view: m.view, log, last_normal, commit }, out);
                }
            }
            Body::StartView { log, commit } => {
                let new = m.view > self.last_normal || self.defects.any_start_view;
                if new && m.view >= self.view {
                    self.log = log.clone();
                    self.enter(m.view, *commit);
                    if self.log.len() > *commit {
                        self.send(m.from, Body::PrepareOk { n: self.log.len() }, out);
                    }
                }
            }
            Body::GetState { after } => {
                if m.view == self.view && self.status == Status::Normal && *after <= self.log.len() {
                    let ops = self.log[*after..].to_vec();
                    self.send(m.from, Body::NewState { after: *after, ops, commit: self.commit }, out);
                }
            }
            Body::NewState { after, ops, commit } => {
                let waiting = self.status == Status::Transfer { view: m.view, after: *after };
                if waiting || self.defects.any_new_state && m.view >= self.view {
                    self.log.truncate(*after);
                    self.log.extend(ops);
                    self.enter(m.view, self.commit.max(*commit));
                    self.send(self.primary(m.view), Body::PrepareOk { n: self.log.len() }, out);
                }
            }
            Body::Recovery { crash } => {
                if self.status == Status::Normal {
                    let state = self.is_primary().then(|| (self.log.clone(), self.commit));
                    self.send(m.from, Body::RecoveryResponse { crash: *crash, state }, out);
                }
            }
            Body::RecoveryResponse { .. } => {}
        }
    }

    fn f(&self) -> usize {
        self.n / 2
    }

    fn primary(&self, view: u8) -> usize {
        view as usize % self.n
    }

    fn send(&self, to: usize, body: Body, out: &mut Vec<Msg>) {
        out.push(Msg { from: self.id, to, view: self.view, body });
    }

    fn to_others(&self, body: Body, out: &mut Vec<Msg>) {
        for to in (0..self.n).filter(|&to| to != self.id) {
            self.send(to, body.clone(), out);
        }
    }

    /// Whether this backup is in the view of the message and has the first `needs` operations. If not,
    /// and the message is not old, it asks the sender for state.
    fn follows(&mut self, m: &Msg, needs: usize, out: &mut Vec<Msg>) -> bool {
        let same = m.view == self.view && self.status == Status::Normal;
        if same && needs <= self.log.len() {
            return true;
        }
        if m.view < self.view {
            return false;
        }
        // In the same view the log is a prefix of the primary's. From an earlier one only the committed part is.
        let after = if same || self.last_normal == m.view { self.log.len() } else { self.commit };
        if self.defects.truncate_first {
            self.log.truncate(after);
        }
        if self.defects.view_first {
            self.view = m.view;
            self.last_normal = m.view;
        }
        self.status = Status::Transfer { view: m.view, after };
        out.push(Msg { from: self.id, to: m.from, view: m.view, body: Body::GetState { after } });
        false
    }

    fn enter(&mut self, view: u8, commit: usize) {
        self.view = view;
        self.last_normal = view;
        self.status = Status::Normal;
        if self.defects.commit_backwards {
            self.commit = self.commit.min(commit);
        }
        self.commit_to(commit);
    }

    fn commit_to(&mut self, commit: usize) {
        while self.commit < commit.min(self.log.len()) {
            self.executed.push(self.log[self.commit]);
            self.commit += 1;
        }
    }

    fn change_view(&mut self, view: u8, out: &mut Vec<Msg>) {
        self.view = view;
        self.promised = view;
        self.status = Status::ViewChange;
        self.view_changes.fill(false);
        if !self.defects.old_votes {
            self.votes.clear();
        }
        self.to_others(Body::StartViewChange, out);
    }

    /// Goes on in the latest view of a majority, once that view's primary is among them.
    fn answer(&mut self, answer: Answer) {
        self.answers.retain(|a| a.from != answer.from);
        self.answers.push(answer);
        let view = self.answers.iter().map(|a| a.view).max().unwrap();
        let state = self.answers.iter().find(|a| a.view == view && a.state.is_some()).and_then(|a| a.state.clone());
        let kept = self.defects.forget_view || view >= self.promised;
        if let Some((log, commit)) = state
            && self.answers.len() > self.f()
            && kept
        {
            self.answers.clear();
            self.log = log;
            self.enter(view, commit);
        }
    }

    fn count_view_change(&mut self, from: usize, out: &mut Vec<Msg>) {
        let before = self.view_changes.iter().filter(|&&v| v).count();
        self.view_changes[from] = true;
        let now = self.view_changes.iter().filter(|&&v| v).count();
        if before < self.f() && now == self.f() {
            let (log, last_normal, commit) = (self.log.clone(), self.last_normal, self.commit);
            let to = self.primary(self.view);
            if to == self.id {
                self.vote(Vote { from: to, view: self.view, log, last_normal, commit }, out);
            } else {
                self.send(to, Body::DoViewChange { log, last_normal, commit }, out);
            }
        }
    }

    fn vote(&mut self, vote: Vote, out: &mut Vec<Msg>) {
        self.votes.retain(|v| v.from != vote.from);
        self.votes.push(vote);
        let own = self.votes.iter().any(|v| v.from == self.id && v.view == self.view);
        if !own || self.votes.len() <= self.f() {
            return;
        }
        let best = self.votes.iter().max_by_key(|v| (v.last_normal, v.log.len())).unwrap();
        self.log = best.log.clone();
        let commit = self.votes.iter().map(|v| v.commit).max().unwrap();
        self.votes.clear();
        self.acked.fill(0);
        self.enter(self.view, commit);
        self.to_others(Body::StartView { log: self.log.clone(), commit }, out);
    }
}
