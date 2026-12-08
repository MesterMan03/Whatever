use super::Arguments;
use anyhow::{Result, bail};
use std::{
    io::{self, Write},
    path::Path,
};
use whatever_engine::{
    packing::{self, Archive},
    project::Project,
};
const HELP: &str = "wmod pak plan <project>\nwmod pak pack <project> --output <new-directory>\nwmod pak info|mods|list|verify <file.wpak>\nwmod pak list <file.wpak> [--mod <id>]\nwmod pak extract <file.wpak> --output <new-directory> [--mod <id>]\nwmod pak unpack <built-project> --output <new-directory>\nUse wmod package for a full game export.\n";
pub fn run(args: &[String]) -> Result<()> {
    let mut stdout = io::stdout().lock();
    let Some((action, tail)) = args.split_first() else {
        stdout.write_all(HELP.as_bytes())?;
        return Ok(());
    };
    if matches!(action.as_str(), "help" | "-h" | "--help") {
        stdout.write_all(HELP.as_bytes())?;
        return Ok(());
    }
    let allowed: &[&str] = match action.as_str() {
        "plan" | "info" | "verify" | "mods" => &[],
        "list" => &["mod"],
        "pack" | "unpack" => &["output"],
        "extract" => &["output", "mod"],
        _ => bail!("unknown pak command; use wmod pak --help"),
    };
    let args = Arguments::parse(tail, allowed)?;
    args.count(1)?;
    let path = Path::new(args.at(0, "input")?);
    match action.as_str() {
        "plan" => {
            let p = Project::open(path)?.for_build()?;
            for r in packing::plan(&p)? {
                writeln!(
                    stdout,
                    "{}/{}\t{}",
                    r.owner,
                    r.path,
                    r.pack
                        .map_or_else(|| "loose".into(), |s| format!("{s}.wpak"))
                )?;
            }
        }
        "pack" => {
            packing::pack_project(&Project::open(path)?, Path::new(args.required("output")?))?
        }
        "unpack" => packing::unpack(&Project::open(path)?, Path::new(args.required("output")?))?,
        "extract" => packing::extract(
            path,
            Path::new(args.required("output")?),
            args.options.get("mod").map(String::as_str),
        )?,
        command => {
            let a = Archive::open(path)?;
            match command {
                "verify" => {
                    a.verify()?;
                    writeln!(stdout, "Verified {} files", a.entries.len())?;
                }
                "info" => writeln!(
                    stdout,
                    "WPAK v1\nFiles: {}\nIndex SHA-256: {}",
                    a.entries.len(),
                    a.index_digest
                )?,
                "mods" => {
                    for owner in a
                        .entries
                        .iter()
                        .map(|e| &e.owner)
                        .collect::<std::collections::BTreeSet<_>>()
                    {
                        writeln!(stdout, "{owner}")?;
                    }
                }
                _ => {
                    for e in &a.entries {
                        if args.options.get("mod").is_none_or(|id| *id == e.owner) {
                            writeln!(stdout, "{}/{}\t{}", e.owner, e.path, e.size)?;
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
