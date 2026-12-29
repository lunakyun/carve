//! Load-check a folder of scripts without running any of their code.
//!
//! Run with: `cargo run --release -p carve-core --example check_scripts -- <folder>`
//!
//! Prints one tab-separated row per problem: file, line, kind, message, code.
//! Then one `FILE` row per script with its number of errors.

use std::path::Path;

fn one_line(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

fn main() {
    let dir = std::env::args().nth(1).expect("give a folder with scripts");
    let mut files: Vec<(String, String)> = std::fs::read_dir(Path::new(&dir))
        .expect("the folder can be read")
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if !name.ends_with(".sk") && !name.ends_with(".carve") {
                return None;
            }
            let bytes = std::fs::read(e.path()).ok()?;
            Some((name, String::from_utf8_lossy(&bytes).into_owned()))
        })
        .collect();
    files.sort();
    let mut clean = 0;
    for file in &files {
        // Alone, so that two scripts with the same command do not clash.
        let out = carve_core::compile::compile_all(std::slice::from_ref(file));
        let errors = out.errors.iter().filter(|e| !e.warning).count();
        for e in &out.errors {
            let kind = if e.warning { "warn" } else { "error" };
            println!(
                "{}\t{}\t{kind}\t{}\t{}",
                file.0,
                e.line,
                one_line(&e.msg),
                one_line(&e.code)
            );
        }
        println!("FILE\t{}\t{errors}\t{}", file.0, file.1.lines().count());
        clean += usize::from(errors == 0);
    }
    println!("TOTAL\t{clean}\t{}", files.len());
}
