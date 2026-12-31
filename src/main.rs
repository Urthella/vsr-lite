use std::process::exit;
use vsr_lite::replica::{Defects, NAMES};
use vsr_lite::sim::{SMALL, World, search, shortest};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => table(),
        [defect] => match Defects::with(defect) {
            Some(defects) => trace(defects),
            None => usage(),
        },
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!("usage: vsr-lite            count how often each defect breaks a promise");
    eprintln!("       vsr-lite DEFECT     show a short schedule in which it does");
    eprintln!("defects: {}", NAMES.join(", "));
    exit(2)
}

fn table() {
    println!("Random schedules in which the replicas break a promise (3 replicas, 4 operations, 80 steps)");
    println!("                         broken       of  steps in a short one");
    let row = |name: &str, n: u64, defects: Defects| {
        let found = search(n, defects, SMALL);
        let steps = shortest(&found, 50, defects, SMALL).map_or("-".to_string(), |s| s.len().to_string());
        println!("  {name:20} {:8} {n:8} {steps:>5}", found.len());
    };
    row("repaired", 1_000_000, Defects::default());
    for defect in NAMES {
        row(defect, 200_000, Defects::with(defect).unwrap());
    }
    row("all six", 200_000, Defects::ALL);
}

fn trace(defects: Defects) {
    let found = search(200_000, defects, SMALL);
    let Some(steps) = shortest(&found, 500, defects, SMALL) else {
        println!("nothing found in 200000 schedules");
        return;
    };
    let mut world = World::new(SMALL.replicas, defects);
    for (i, step) in steps.iter().enumerate() {
        let violation = world.step(step);
        println!("{:3}. {step}", i + 1);
        let r = &world.replicas[step.replica()];
        println!("       now {}: view {}, {:?}, log {:?}, {} committed", r.id, r.view, r.status, r.log, r.commit);
        if let Some(v) = violation {
            println!("Broken: {v}.");
        }
    }
}
