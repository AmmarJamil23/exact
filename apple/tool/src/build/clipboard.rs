use super::*;

pub use exact_apple_stamp::clipboard_writer;

pub(crate) fn select(
    plan: &exact_plan::Plan,
    manifest: &serde_json::Value,
    standalone: bool,
) -> std::result::Result<bool, String> {
    let selected = exact_apple_stamp::clipboard_writer(plan, manifest)?;
    if selected && !standalone && plan.account_call().is_none() {
        return Err(
            "copyText requires a standalone UIKit product with the clipboard writer linked".into(),
        );
    }
    Ok(selected)
}

pub(super) fn link(
    prefix: &str,
    header: &mut String,
    registry: &mut String,
    sources: &mut Vec<PathBuf>,
) {
    register(prefix, header, registry);
    sources.push(root().join("apple/clipboard/ClipboardCommands.swift"));
}

pub fn register(prefix: &str, header: &mut String, registry: &mut String) {
    *header += &format!(
        "void {prefix}take_clipboard(void *, void *, void (*)(void *, const uint8_t *, size_t));\n"
    );
    *registry += &format!("let takeClipboardWrites = {prefix}take_clipboard\n");
}

pub fn attach(
    out: &Path,
    sdk: &str,
    triple: &str,
    swift_cache_root: &Path,
    args: &mut Vec<String>,
    link: Option<&mut Vec<String>>,
) -> Result<()> {
    Adapter::Clipboard.attach(out, sdk, triple, swift_cache_root, args, link)
}

pub(super) enum Adapter {
    Clipboard,
    Background { has_exact_modules: bool },
}

impl Adapter {
    /// Both Swift 6 adapters link one copy of ExactModules. Background tasks
    /// (LLP 1266.003) follow the clipboard writer when the app uses both.
    pub(super) fn attach(
        self,
        out: &Path,
        sdk: &str,
        triple: &str,
        cache: &Path,
        args: &mut Vec<String>,
        link: Option<&mut Vec<String>>,
    ) -> Result<()> {
        use exact_module_schema::codegen::{generate_swift6, pascal_slug};
        let (name, slice, schema, runtime) = match self {
            Self::Clipboard => ("Clipboard", "core", exact_pkg_clipboard::schema(), true),
            Self::Background { has_exact_modules } => (
                "Background",
                "sync",
                exact_pkg_background::schema(),
                !has_exact_modules,
            ),
        };
        let adapter = format!("Exact{name}Adapter");
        let package = format!("modules/packages/{}/swift", name.to_ascii_lowercase());
        let dir = root().join(package);
        let file = out.join(format!("Exact{name}{}.swift", pascal_slug(slice)));
        let code = generate_swift6(&schema, slice, "ExactModules").map_err(|e| e.to_string())?;
        fs::write(&file, code.content).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut sources = vec![file];
        let mut includes = Vec::new();
        match self {
            Self::Clipboard => {
                includes.extend(["-I".into(), dir.join("include").display().to_string()])
            }
            Self::Background { .. } => sources.push(dir.join("ExactBackgroundStore.swift")),
        }
        sources.push(dir.join(format!("Exact{name}.swift")));
        let separate = link.is_some();
        let flags = separate
            .then(|| native_views::reuse::cache_flags(cache))
            .transpose()?
            .unwrap_or_default();
        let compile = |module: &str, inputs: &[PathBuf], destination: &Path| -> Result<()> {
            let mut command = swift_link::optimized_module(module, "6", sdk, triple);
            command.extend_from_slice(&includes);
            command.extend(strings(&[
                "-I",
                &out.display().to_string(),
                "-emit-library",
                "-static",
            ]));
            swift_link::emit_module(&mut command, destination, module);
            command.extend_from_slice(&flags);
            if separate && module == "ExactModules" {
                command.push("-enable-library-evolution".into());
                swift_link::emit_interface(&mut command, out, module);
            }
            command.extend(inputs.iter().map(|s| s.display().to_string()));
            let archive = out.join(format!("lib{module}.a"));
            command.extend(["-o".into(), archive.display().to_string()]);
            run_swift(&command, cache).map(drop)
        };
        if runtime {
            let source = root().join("modules/apple-runtime/ExactModules.swift");
            compile("ExactModules", &[source], out)?;
        }
        let destination = separate
            .then(|| native_views::reuse::sdk_directory(out, &adapter, args))
            .transpose()?;
        compile(&adapter, &sources, destination.as_deref().unwrap_or(out))?;
        args.extend(includes);
        let linker = link.unwrap_or(args);
        linker.extend([
            "-L".into(),
            out.display().to_string(),
            format!("-l{adapter}"),
        ]);
        if runtime {
            linker.push("-lExactModules".into());
        }
        Ok(())
    }
}
