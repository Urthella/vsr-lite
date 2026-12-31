# vsr-lite

[Viewstamped Replication Revisited](https://dspace.mit.edu/handle/1721.1/71763) (Liskov and Cowling, 2012) keeps copies of a service on several machines, like Raft and Paxos. Followed to the letter, it can lose data that it promised to keep. [Jack Vanlightly](https://jack-vanlightly.com/analyses/2022/12/20/vr-revisited-an-analysis-with-tlaplus) found out how, with TLA+.

This is that protocol in a few hundred lines of Rust without dependencies, with **a switch for each defect**. A search through random schedules shows for six of them that one alone is enough to break a promise. The seventh has a schedule written by hand. With all of them repaired the search finds nothing:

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
With up to 2 crashes
  repaired                    0  1000000     -
  forget_view                 0  1000000     -
  all seven                7786   200000    10
```

A schedule says who does something next: a client asks, a replica gives up on its primary, a replica crashes, or a message arrives. Messages may be late, in any order, repeated or lost. The promises are:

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
| `forget_view` | A replica that crashed comes back in the latest view that the others know. It may have promised to leave that view. | Write the promise to disk before making it, and wait for that view |

Some of these are things that the paper says, and some are things that it leaves open. What it says is taken from the passages that Vanlightly quotes. The first six but `any_new_state` are his findings; that one turned up here, when the search still found errors in the "repaired" protocol.

## Crashes

A replica that crashes loses all it had in memory. The paper's recovery protocol gets it back from a majority of the others and needs no disk. Michael, Ports, Sharma and Szekeres [showed in 2017](https://doi.org/10.4230/LIPIcs.DISC.2017.36) that this is not enough: the replica forgets which views it promised to leave.

It takes two crashes, one after the other, and three messages that are late at the right moment. The random search did not meet that once in a million schedules, so this one is written by hand. `cargo run --release -- forget_view`:

```text
  1. 1 gives up on its primary
       now 1: view 1, ViewChange, log [], 0 committed
  2. 1 crashes and starts again
       now 1: view 0, Recovering, log [], 0 committed
  3. 1 -> 0, view 0: Recovery after crash 1
       now 0: view 0, Normal, log [], 0 committed
  4. 1 -> 2, view 0: Recovery after crash 1
       now 2: view 0, Normal, log [], 0 committed
  5. 0 -> 1, view 0: RecoveryResponse for crash 1 with log [], 0 committed
       now 1: view 0, Recovering, log [], 0 committed
  6. 2 -> 1, view 0: RecoveryResponse for crash 1
       now 1: view 0, Normal, log [], 0 committed
  7. 1 -> 2, view 1: StartViewChange
       now 2: view 1, ViewChange, log [], 0 committed
  8. 2 crashes and starts again
       now 2: view 0, Recovering, log [], 0 committed
  9. 2 -> 0, view 0: Recovery after crash 1
       now 0: view 0, Normal, log [], 0 committed
 10. 2 -> 1, view 0: Recovery after crash 1
       now 1: view 0, Normal, log [], 0 committed
 11. 0 -> 2, view 0: RecoveryResponse for crash 1 with log [], 0 committed
       now 2: view 0, Recovering, log [], 0 committed
 12. 1 -> 2, view 0: RecoveryResponse for crash 1
       now 2: view 0, Normal, log [], 0 committed
 13. a client asks 0 for operation 1
       now 0: view 0, Normal, log [1], 0 committed
 14. 0 -> 2, view 0: Prepare operation 1 as number 1, 0 committed
       now 2: view 0, Normal, log [1], 0 committed
 15. 2 -> 0, view 0: PrepareOk up to 1
       now 0: view 0, Normal, log [1], 1 committed
 16. 2 -> 1, view 1: StartViewChange
       now 1: view 1, ViewChange, log [], 0 committed
 17. 2 -> 1, view 1: DoViewChange with log [] of view 0, 0 committed
       now 1: view 1, Normal, log [], 0 committed
Broken: operation 1 was committed, and the primary of view 1 does not have it.
```

Replica 0 has a majority for operation 1 in step 15, and 1 has one for a view without it in step 17. Replica 2 is in both.

The repair here is the one write to disk that the first version of the protocol, from 1988, had. The authors of the 2017 paper repair it without a disk. The count of its crashes is on the disk too, so that a replica does not take an answer to an earlier crash for a new one; the paper has a number for that which must never come twice. The price of the write: a replica that promised to go to a later view stays out until the others are there too.

## What it does not show

- Zero in a million random schedules is not a proof. Vanlightly's [TLA+ specifications](https://github.com/Vanlightly/vsr-tlaplus) go through every state, for small limits.
- With crashes it says less still: the random search does not find `forget_view` either, so its zero is no evidence for that repair. The handwritten schedule is, for that one case.
- The counts say how often this search meets a defect. They do not say how likely it is in a real system.
- Reconfiguration, checkpoints and the client table are left out.
- At most one of the 3 replicas is down at a time. The protocol promises nothing beyond that.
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
