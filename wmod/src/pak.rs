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
const HELP: &str = "wmod pak plan <project>\nwmod pak pack <project> --output <new-directory> [--script-cache] [--pre-cook]\nwmod pak info|mods|list|verify <file.wpak>\nwmod pak list <file.wpak> [--mod <id>]\nwmod pak extract <file.wpak> --output <new-directory> [--mod <id>]\nwmod pak unpack <built-project> --output <new-directory>\nUse --encrypt with plan or pack. Use --password-stdin to supply a password through a pipe.\nUse wmod package for a full game export.\n";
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
        "plan" => &["encrypt"],
        "info" | "verify" | "mods" => &["password-stdin"],
        "list" => &["mod", "password-stdin"],
        "pack" => &[
            "encrypt",
            "output",
            "password-stdin",
            "script-cache",
            "pre-cook",
        ],
        "unpack" => &["output", "password-stdin"],
        "extract" => &["output", "mod", "password-stdin"],
        _ => bail!("unknown pak command; use wmod pak --help"),
    };
    let args = Arguments::parse(tail, allowed)?;
    args.count(1)?;
    let path = Path::new(args.at(0, "input")?);
    match action.as_str() {
        "plan" => {
            let mut p = Project::open(path)?.for_build()?;
            p.build.encrypt_packs |= args.options.contains_key("encrypt");
            for r in packing::plan(&p)? {
                writeln!(
                    stdout,
                    "{}/{}\t{}",
                    r.owner,
                    r.path,
                    r.pack.map_or_else(
                        || "loose".into(),
                        |s| if r.compress {
                            format!("{s}.wpak")
                        } else {
                            format!("{s}.wpak\tstored")
                        }
                    )
                )?;
            }
        }
        "pack" => {
            let mut project = Project::open(path)?;
            super::build_password(&mut project, &args)?;
            project.build.pre_cook |= args.options.contains_key("pre-cook");
            packing::pack_project_options(
                &project,
                Path::new(args.required("output")?),
                args.options.contains_key("script-cache"),
            )?
        }
        "unpack" => {
            let mut project = Project::open(path)?;
            super::with_unlock(&args, |pw| {
                project.build.password = pw.cloned();
                packing::unpack(&project, Path::new(args.required("output")?))
            })?;
        }
        "extract" => super::with_unlock(&args, |pw| {
            packing::extract(
                path,
                Path::new(args.required("output")?),
                args.options.get("mod").map(String::as_str),
                pw,
            )
        })?,
        command => {
            let a = super::with_unlock(&args, |pw| Archive::unlock(path, pw))?;
            match command {
                "verify" => {
                    a.verify()?;
                    writeln!(stdout, "Verified {} files", a.entries.len())?;
                }
                "info" => writeln!(
                    stdout,
                    "WPAK {}\nFiles: {}\nIndex SHA-256: {}",
                    if a.encrypted() {
                        "v2 (encrypted)"
                    } else {
                        "v1"
                    },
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
