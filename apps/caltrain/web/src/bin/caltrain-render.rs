//! Render Caltrain's pages from the web build's plan (LLP 1048.000 D1, D9).

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    exact_render::main(
        include_bytes!(concat!(env!("OUT_DIR"), "/app.plan")),
        caltrain_data::Caltrain::default,
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {}
