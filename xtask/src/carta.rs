//! `cargo xtask carta`: the shard's land as cartas, and whether it is still what
//! `data/carta.lock.toml` says (RFC-0068). The rules are `uo_data::carta`'s; a test of `uo-data`
//! holds every change to the lock.

use std::fs;
use std::io::ErrorKind;
use std::num::NonZeroUsize;
use std::path::Path;
use std::thread;

use uo_data::carta::Carta;
use uo_data::carta::lock::{self, LANDS, Locked};

const LOCK: &str = "data/carta.lock.toml";
const USAGE: &str =
    "usage: cargo xtask carta check | lock | write <dir> | diff <a.carta> <b.carta>";

/// Runs `cargo xtask carta <args>`.
pub(crate) fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["check"] => {
            let wrong = lock::check(&locked(root)?, &grow(|_, _| Ok(()))?);
            if wrong.is_empty() {
                Ok(())
            } else {
                Err(format!("carta: {}", wrong.join("\n  ")))
            }
        }
        ["lock"] => {
            let now = grow(|_, _| Ok(()))?;
            let text = lock::renew(&locked(root)?, &now).map_err(|err| err.to_string())?;
            fs::write(root.join(LOCK), text).map_err(|err| format!("{LOCK}: {err}"))?;
            println!("[xtask] wrote {LOCK}");
            Ok(())
        }
        ["write", dir] => {
            let dir = Path::new(dir);
            fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
            grow(|name, carta| {
                let path = dir.join(format!("{name}.carta"));
                let file = carta.to_file().map_err(|err| err.to_string())?;
                fs::write(&path, &file).map_err(|err| format!("{}: {err}", path.display()))?;
                println!("[xtask] wrote {} ({} bytes)", path.display(), file.len());
                Ok(())
            })?;
            Ok(())
        }
        ["diff", a, b] => diff(Path::new(a), Path::new(b)),
        _ => Err(USAGE.to_owned()),
    }
}

/// What the lock says; nothing when there is none yet.
fn locked(root: &Path) -> Result<Vec<Locked>, String> {
    match fs::read_to_string(root.join(LOCK)) {
        Ok(source) => lock::read(&source).map_err(|err| format!("{LOCK}: {err}")),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(format!("{LOCK}: {err}")),
    }
}

/// Compiles every land, tells `each` its name and carta, and says what it is.
fn grow(each: impl Fn(&str, &Carta) -> Result<(), String>) -> Result<Vec<Locked>, String> {
    let threads = thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    let mut now = Vec::new();
    for land in LANDS {
        let name = format!("{}-{}", land.place, land.seed);
        let carta = land
            .compile(threads)
            .map_err(|err| format!("{name}: {err}"))?;
        let line = Locked::of(land, &carta).map_err(|err| format!("{name}: {err}"))?;
        println!(
            "[xtask] {name}: {} ({} leaves)",
            line.root,
            carta.leaf_count()
        );
        each(&name, &carta)?;
        now.push(line);
    }
    Ok(now)
}

/// Tells which chunks of two files differ.
fn diff(a: &Path, b: &Path) -> Result<(), String> {
    let open = |path: &Path| {
        let file = fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
        Carta::from_file(&file).map_err(|err| format!("{}: {err}", path.display()))
    };
    let changed = open(a)?.diff(&open(b)?).map_err(|err| err.to_string())?;
    for it in &changed {
        let what = match (it.matter, it.look) {
            (true, true) => "shape and look",
            (true, false) => "shape",
            _ => "look",
        };
        println!("chunk at ({}, {}): {what}", it.at.0, it.at.1);
    }
    println!("{} chunk(s) differ", changed.len());
    Ok(())
}
