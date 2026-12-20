use exact_apple_tool::build::{self, Options};
use serde_json::json;
use std::{env, fs, path::Path};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [app, mode, source, out] = args.as_slice() else {
        return Err("supply app, mode, source and receipt path".into());
    };
    if mode == "plan" {
        let compiled = contract::compile_path_collection_mapped(Path::new(source))
            .map_err(|d| format!("{d:?}"))?;
        fs::write(out, compiled.envelope)?;
        return Ok(());
    }
    let options = Options {
        simulator: true,
        development: mode == "development",
        reference: false,
    };
    let result = match app.as_str() {
        "local" => build::build_origin_product(options),
        other => build::build_app_from(options, other, Path::new(source)),
    };
    let receipt = match result {
        Ok(product) => json!({"product": product}),
        Err(error) => json!({"refusal": error.to_string()}),
    };
    fs::write(out, serde_json::to_vec_pretty(&receipt)?)?;
    Ok(())
}
