//! Command-line parsing, validation and file output for Forma bindings.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str =
    "usage: contract forma gen ts|rust|swift|kotlin <app dir | app.contract | file.forma> [-o <dir>]";

pub fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (mut target, mut input, mut out) = (None, None, None);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" if i + 1 < args.len() => {
                out = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
            t @ ("ts" | "rust" | "swift" | "kotlin") if target.is_none() => {
                target = Some(t.to_string())
            }
            path if input.is_none() && !path.starts_with('-') => input = Some(path.to_string()),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    let (Some(target), Some(input)) = (target, input) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if crate::forma::refuse_input(Path::new(&input)) {
        return ExitCode::from(2);
    }
    let app = Path::new(&input);
    let design = crate::forma::design(app);
    let beside = app.parent().unwrap_or(Path::new("."));
    let root = if app.is_dir() {
        app
    } else if app.ends_with("app.contract") {
        beside
    } else {
        // A design file can live in a subdirectory of the app that names it.
        let canonical = design.as_ref().and_then(|path| path.canonicalize().ok());
        beside
            .ancestors()
            .find(|dir| {
                dir.join("app.contract").is_file()
                    && crate::forma::design(dir).and_then(|path| path.canonicalize().ok())
                        == canonical
            })
            .unwrap_or(beside)
    };
    let contract = root.join("app.contract");
    let params = contract::forma_params::params_of(&contract);
    // Lay package designs beside an empty app design (LLP 1121 D11).
    let Some(path) = design.or_else(|| {
        ((app == root || app == contract) && !params.packages.is_empty())
            .then(|| root.join("app.forma"))
    }) else {
        eprintln!("contract forma gen: {input} has no design (an app.forma, or the file app.json's \"forma\" names)");
        return ExitCode::from(2);
    };
    if contract.is_file() {
        if let Err(e) = contract::compile_path(&contract) {
            eprintln!("{}: {}: {}", contract.display(), e.id, e.message);
            return ExitCode::from(1);
        }
    }
    let files = match std::fs::read_to_string(&path)
        .or_else(|e| match path.exists() || params.packages.is_empty() {
            true => Err(e),
            false => Ok("forma app\n".to_string()),
        })
        .map_err(|e| vec![e.to_string()])
        .and_then(|src| contract::forma_gen::files(&target, &path, &src, &params))
    {
        Ok(files) => files,
        Err(all) => {
            for e in all {
                eprintln!("{e}");
            }
            return ExitCode::from(1);
        }
    };
    let dir = out.unwrap_or_else(|| root.join(".exact").join("forma"));
    for (name, text) in files {
        let file = dir.join(name);
        // Unchanged, not written: a watcher sees nothing move.
        if std::fs::read_to_string(&file).is_ok_and(|old| old == text) {
            continue;
        }
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, text)) {
            eprintln!("contract forma gen: {}: {e}", file.display());
            return ExitCode::from(2);
        }
        println!("{}", file.display());
    }
    ExitCode::SUCCESS
}
