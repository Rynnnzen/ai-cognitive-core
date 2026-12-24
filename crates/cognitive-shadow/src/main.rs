//! cognitive-shadow — G1 stub: `cognitive-shadow baseline <db-copy>` prints table counts
//! (read-only). Full Python-vs-Rust shadow harness arrives in G6.
use cognitive_core::db::manager::MemoryManager;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match (a.get(1).map(String::as_str), a.get(2)) {
        (Some("baseline"), Some(p)) => {
            match MemoryManager::open_read_only(p).and_then(|m| m.baseline()) {
                Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1)
                }
            }
        }
        _ => {
            eprintln!("usage: cognitive-shadow baseline <db-copy-path>");
            std::process::exit(2)
        }
    }
}
