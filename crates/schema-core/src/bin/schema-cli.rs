use std::path::PathBuf;
use std::time::Instant;

use schema_core::{Index, Query, fixed_drives, store};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = store::default_path();
    match args.first().map(String::as_str) {
        Some("index") => {
            let roots: Vec<PathBuf> =
                if args.len() > 1 { args[1..].iter().map(PathBuf::from).collect() } else { fixed_drives() };
            let started = Instant::now();
            let index = Index::scan(&roots);
            println!("indexed {} entries under {roots:?} in {:.2?}", index.len(), started.elapsed());
            store::save(&index, &file).expect("failed to save index");
            println!("saved to {}", file.display());
        }
        Some("search") if args.len() > 1 => {
            let started = Instant::now();
            let index = store::load(&file).unwrap_or_else(|e| {
                eprintln!("cannot read {} ({e}); run `schema-cli index` first", file.display());
                std::process::exit(1)
            });
            println!("loaded {} entries in {:.2?}", index.len(), started.elapsed());
            let query = Query::parse(&args[1..].join(" "));
            for _ in 0..3 {
                index.search(&query, 25);
            }
            let started = Instant::now();
            let results = index.search(&query, 25);
            let took = started.elapsed();
            for &id in &results.ids {
                println!("{}", index.path(id));
            }
            println!("{} matches in {took:.2?}", results.total);
        }
        Some("refresh") => {
            let shared: schema_core::SharedIndex = std::sync::Arc::new(store::load(&file).expect("run `schema-cli index` first").into());
            println!("loaded");
            std::thread::sleep(std::time::Duration::from_secs(3));
            let started = Instant::now();
            schema_core::refresh(&shared, &fixed_drives());
            println!("refreshed {} entries in {:.2?}", shared.read().len(), started.elapsed());
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        Some("bench") => {
            let index = store::load(&file).expect("run `schema-cli index` first");
            println!("{} entries", index.len());
            for text in BENCH_QUERIES {
                let query = Query::parse(text);
                let mut runs: Vec<_> = (0..15)
                    .map(|_| {
                        let started = Instant::now();
                        let total = index.search(&query, 200).total;
                        (started.elapsed(), total)
                    })
                    .collect();
                runs.sort();
                println!("{:>8.2?}  {:>9} hits  {text}", runs[runs.len() / 2].0, runs[0].1);
            }
        }
        _ => eprintln!("usage: schema-cli index [roots...] | schema-cli search <query> | schema-cli refresh | schema-cli bench"),
    }
}

const BENCH_QUERIES: &[&str] = &[
    "a",
    "e",
    "ch",
    "chrome",
    "notepad",
    "visual studio code",
    "xyzzyq",
    "*.pdf",
    "ext:mp4,mkv,avi",
    "type:image",
    "size:>1gb",
    "modified:<1d",
    "readme in:node_modules",
    "dll in:system32",
    "type:folder downloads",
];
