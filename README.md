# vsr-lite

[Viewstamped Replication Revisited](https://dspace.mit.edu/handle/1721.1/71763) (Liskov and Cowling, 2012) keeps copies of a service on several machines, like Raft and Paxos. Followed to the letter, it can lose data that it promised to keep. [Jack Vanlightly](https://jack-vanlightly.com/analyses/2022/12/20/vr-revisited-an-analysis-with-tlaplus) found out how, with TLA+.

This is that protocol in a few hundred lines of Rust without dependencies, with **a switch for each defect**. A search through random schedules shows that each one is enough to break a promise, and that nothing breaks with all of them repaired:

```text
Random schedules in which the replicas break a promise (3 replicas, 4 operations, 80 steps)
                         broken       of  steps in a short one
  repaired                    0  1000000     -
  truncate_first              7   200000    18
  view_first                416   200000    13
  any_start_view            596   200000    13
  any_new_state              88   200000    14
  commit_backwards         8118   200000    10
  old_votes                 158   200000    14
  all six                 17585   200000    10
```

A schedule says who does something next: a client asks, a replica gives up on its primary, or a message arrives. Messages may be late, in any order, repeated or lost. The promises are:

- an operation that was committed is still there after a view change,
- all replicas execute the same operations in the same order,
- and no replica executes one twice.

## See one happen

`cargo run --release -- any_start_view` takes a schedule that breaks a promise, leaves out every step that it does not need, and tells the rest:

```text
  1. 0 gives up on its primary
       now 0: view 1, ViewChange, log [], 0 committed
  2. 0 -> 1, view 1: StartViewChange
       now 1: view 1, ViewChange, log [], 0 committed
  3. 0 -> 2, view 1: StartViewChange
       now 2: view 1, ViewChange, log [], 0 committed
  4. 2 -> 1, view 1: DoViewChange with log [] of view 0, 0 committed
       now 1: view 1, Normal, log [], 0 committed
  5. 0 gives up on its primary
       now 0: view 2, ViewChange, log [], 0 committed
  6. a client asks 1 for operation 1
       now 1: view 1, Normal, log [1], 0 committed
  7. 1 -> 2, view 1: StartView with log [], 0 committed
       now 2: view 1, Normal, log [], 0 committed
  8. 1 -> 2, view 1: Prepare operation 1 as number 1, 0 committed
       now 2: view 1, Normal, log [1], 0 committed
  9. 2 -> 1, view 1: PrepareOk up to 1
       now 1: view 1, Normal, log [1], 1 committed
 10. 1 -> 2, view 1: StartView with log [], 0 committed
       now 2: view 1, Normal, log [], 0 committed
 11. 0 -> 2, view 2: StartViewChange
       now 2: view 2, ViewChange, log [], 0 committed
 12. 2 -> 0, view 2: StartViewChange
       now 0: view 2, ViewChange, log [], 0 committed
 13. 0 -> 2, view 2: DoViewChange with log [] of view 0, 0 committed
       now 2: view 2, Normal, log [], 0 committed
Broken: operation 1 was committed, and the primary of view 2 does not have it.
```

Replica 2 said in step 9 that it has operation 1. In step 10 an old message arrives again, and it forgets the operation. In step 13 it becomes primary without it.

## The defects

| Switch | The defect | The repair |
|---|---|---|
| `truncate_first` | A replica that learns of a later view drops what it has not seen committed, then asks for the rest. If the answer is late, the operation may be gone. | Drop it when the answer is here |
| `view_first` | It takes the new view number when it asks. Its old log then looks like one of the new view. | Take number and log together |
| `any_start_view` | A late `StartView` overwrites what the replica has acknowledged since. | Refuse one for a view that it was already in |
| `any_new_state` | A late `NewState` does the same. | Accept only the answer that it waits for |
| `commit_backwards` | A `StartView` with a lower commit number sets the replica's own back. It executes operations again. | The commit number only goes up |
| `old_votes` | A new primary counts `DoViewChange` messages that were sent for an earlier view. | Count only those of this view |

Some of these are things that the paper says, and some are things that it leaves open. What it says is taken from the passages that Vanlightly quotes. All but `any_new_state` are his findings; that one turned up here, when the search still found errors in the "repaired" protocol.

## What it does not show

- Zero in a million random schedules is not a proof. Vanlightly's [TLA+ specifications](https://github.com/Vanlightly/vsr-tlaplus) go through every state, for small limits.
- The counts say how often this search meets a defect. They do not say how likely it is in a real system.
- A replica here never crashes. The recovery protocol, reconfiguration, checkpoints and the client table are left out.
- Nothing is about progress. A protocol that does nothing would pass too, so the tests check that operations are committed, before and after view changes.

For an implementation to use, look at [penberg/vsr-rs](https://github.com/penberg/vsr-rs) or at [TigerBeetle](https://github.com/tigerbeetle/tigerbeetle), which runs on this protocol.

## Use it as a library

```rust
use vsr_lite::replica::Defects;
use vsr_lite::sim::{SMALL, search, walk};

let defects = Defects { old_votes: true, ..Defects::default() };
let seeds = search(50_000, defects, SMALL);
let (steps, violation, _) = walk(seeds[0], defects, SMALL);
println!("{} after {} steps", violation.unwrap(), steps.len());
```

## Development

```sh
cargo test
```

`nix develop` gives a shell with everything in it. CI measures the outputs on this page again.

MIT
