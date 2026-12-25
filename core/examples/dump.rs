//! Prints everything the core reads from a file, for tests and for a look from
//! Terminal: dump <file> [max rows]. One line per item, fields separated by tabs.
use data_core::{Control, Error, Limits, View};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    let path = std::path::PathBuf::from(arguments.next().expect("dump <file> [max rows]"));
    let rows = arguments.next().and_then(|n| n.to_str()?.parse().ok()).unwrap_or(1000);
    let limits = Limits { rows, ..Limits::default() };
    let control = Arc::new(Control::new(Duration::from_secs(10)));
    let start = Instant::now();
    let mut document = match data_core::open(&path, &control) {
        Ok(d) => d,
        Err(e) => return println!("error\t{e}"),
    };
    println!("format\t{}\tfirst\t{}", document.format(), document.first());
    eprintln!("open {:?}", start.elapsed());
    for (i, node) in document.nodes().to_vec().iter().enumerate() {
        println!("node\t{}\t{:?}\t{}\t{}", node.depth, node.kind, node.name, node.detail);
        for view in [View::Data, View::Structure] {
            if view == View::Structure && node.structure.is_empty() {
                continue;
            }
            control.restart(control.order(), limits.time);
            let start = Instant::now();
            match document.table(i, view, &limits) {
                Err(Error::Message(e)) => println!("{view:?} error\t{e}"),
                Err(e) => println!("{view:?} stopped\t{e}"),
                Ok(t) => {
                    println!("{view:?}\t{}", t.summary);
                    t.notices.iter().for_each(|n| println!("notice\t{n}"));
                    let columns: Vec<_> = t.columns.iter().map(|c| format!("{}:{}{}", c.name, c.detail, if c.numeric { ":right" } else { "" })).collect();
                    println!("columns\t{}", columns.join("\t"));
                    for row in t.cells.chunks(t.columns.len().max(1)) {
                        println!("row\t{}", row.iter().map(|c| format!("{:?}={}", c.kind, c.text)).collect::<Vec<_>>().join("\t"));
                    }
                }
            }
            if start.elapsed() > Duration::from_millis(300) {
                eprintln!("{} {view:?} {:?}", node.name, start.elapsed());
            }
        }
    }
}
