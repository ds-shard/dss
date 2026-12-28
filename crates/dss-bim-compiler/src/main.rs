//! `dss-bim-compile`: compiles one blueprint into its `.dssbim`, its `.dssmap` and its plan
//! (RFC-0065 §5).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use dss_bim_compiler::snapshot::encode;
use dss_bim_compiler::{Blueprint, Library, plan};

const USAGE: &str = "usage: dss-bim-compile <blueprint.toml> [--out <file.dssbim>] \
                     [--emit-map <file.dssmap>] [--emit-svg <file.svg>] \
                     [--param <name>=<value>]... [--seed <n>] [--library <blueprints dir>]";

#[derive(Default)]
struct Args {
    blueprint: PathBuf,
    out: Option<PathBuf>,
    map: Option<PathBuf>,
    svg: Option<PathBuf>,
    params: BTreeMap<String, i64>,
    seed: u64,
    library: Option<PathBuf>,
}

fn main() -> ExitCode {
    match parse(std::env::args().skip(1)).and_then(|args| run(&args)) {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("dss-bim-compile: {e}");
            ExitCode::FAILURE
        }
    }
}

fn parse(mut words: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut args = Args::default();
    let mut blueprint = None;
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("{word} what? {USAGE}"));
        match word.as_str() {
            "--out" => args.out = Some(value()?.into()),
            "--emit-map" => args.map = Some(value()?.into()),
            "--emit-svg" => args.svg = Some(value()?.into()),
            "--library" => args.library = Some(value()?.into()),
            "--seed" => args.seed = value()?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--param" => {
                let pair = value()?;
                let (name, number) = pair.split_once('=').ok_or(USAGE)?;
                let number = number.parse().map_err(|e| format!("--param {name}: {e}"))?;
                args.params.insert(name.to_string(), number);
            }
            _ if word.starts_with('-') || blueprint.is_some() => return Err(USAGE.into()),
            _ => blueprint = Some(word.into()),
        }
    }
    args.blueprint = blueprint.ok_or(USAGE)?;
    Ok(args)
}

/// The `blueprints/` a file is in: the first directory above it that has a projection.
fn library_of(blueprint: &Path) -> Result<PathBuf, String> {
    let path = blueprint
        .canonicalize()
        .map_err(|e| format!("{}: {e}", blueprint.display()))?;
    let mut above = path.ancestors().skip(1);
    let found = above.find(|dir| dir.join("projection.toml").is_file());
    let none = "no projection.toml above it: name the directory with --library";
    Ok(found.ok_or(none)?.to_path_buf())
}

fn run(args: &Args) -> Result<String, String> {
    let named = args.blueprint.display();
    let text = std::fs::read_to_string(&args.blueprint).map_err(|e| format!("{named}: {e}"))?;
    let source = Blueprint::parse(&text).map_err(|e| format!("{named}: {e}"))?;
    let library = match &args.library {
        Some(dir) => dir.clone(),
        None => library_of(&args.blueprint)?,
    };
    let library = Library::open(&library)?;
    let compiled = library.compile(&source, &args.params, args.seed)?;
    let write = |path: &Path, bytes: &[u8]| {
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    };
    if let Some(path) = &args.svg {
        // Drawn even when it is wrong: the drawing says what and where.
        let drawn = plan::draw(compiled.building.as_ref(), &compiled.findings);
        write(path, drawn.as_bytes())?;
    }
    let building = compiled.sound().map_err(|findings| {
        let lines: Vec<_> = findings.iter().map(ToString::to_string).collect();
        format!("{named} is wrong:\n{}", lines.join("\n"))
    })?;
    if let Some(path) = &args.out {
        write(path, &encode(&building))?;
    }
    if let Some(path) = &args.map {
        let projected = dss_bim_compiler::map::project(&building, &library.projection)
            .map_err(|e| format!("{named}: {e}"))?;
        write(path, &dss_bim_compiler::map::encode(&projected))?;
    }
    Ok(format!(
        "{}: {} cells, {} walls, {} portals",
        building.id,
        building.cells.len(),
        building.walls.len(),
        building.portals.len()
    ))
}
