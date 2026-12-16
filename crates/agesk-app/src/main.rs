//! Runs the app directly on the macOS (AppKit) backend: `cargo run -p agesk-app`.
//! `nsh run` builds its own runner from `nsh.json` and does not use this file.

#[cfg(target_os = "macos")]
fn main() -> impl std::process::Termination {
    env_logger::init();
    nsh_platform_macos::run_app(
        nsh_platform_macos::AppSource::Rust(nsh_platform_macos::Root::of::<agesk_app::App>()),
        nsh_platform_macos::AppOptions {
            title: "agesk".to_owned(),
            size: (1100, 720),
            ..Default::default()
        },
    )
}

#[cfg(not(target_os = "macos"))]
compile_error!("agesk targets macOS only (MVP).");
