use std::process::exit;
use vsr_lite::replica::{Defects, NAMES};
use vsr_lite::sim::{Bounds, CRASHES, SMALL, World, search, shortest, two_forget};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => table(),
        [defect] => match Defects::with(defect) {
            Some(defects) => trace(defect, defects),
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
    let row = |name: &str, n: u64, defects: Defects, b: Bounds| {
        let found = search(n, defects, b);
        let steps = shortest(&found, 50, defects, b).map_or("-".to_string(), |s| s.len().to_string());
        println!("  {name:20} {:8} {n:8} {steps:>5}", found.len());
    };
    row("repaired", 1_000_000, Defects::default(), SMALL);
    for defect in &NAMES[..6] {
        row(defect, 200_000, Defects::with(defect).unwrap(), SMALL);
    }
    println!("With up to 2 crashes");
    row("repaired", 1_000_000, Defects::default(), CRASHES);
    row(NAMES[6], 1_000_000, Defects::with(NAMES[6]).unwrap(), CRASHES);
    row("all seven", 200_000, Defects::ALL, CRASHES);
}

fn trace(defect: &str, defects: Defects) {
    let steps = if defect == "forget_view" {
        two_forget()
    } else {
        shortest(&search(200_000, defects, SMALL), 500, defects, SMALL).expect("the table shows that there are some")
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
