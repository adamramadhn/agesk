//! Runs the app directly on the desktop backend: AppKit on macOS, GTK 4 on Linux
//! (`cargo run -p agesk-app`). `nsh run` builds its own runner from `nsh.json` and does
//! not use this file.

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

#[cfg(target_os = "linux")]
fn main() -> impl std::process::Termination {
    env_logger::init();
    nsh_platform_linux::run_app(
        nsh_platform_linux::AppSource::Rust(nsh_platform_linux::Root::of::<agesk_app::App>()),
        nsh_platform_linux::AppOptions {
            app_id: "dev.agesk.app".to_owned(),
            title: "agesk".to_owned(),
            size: (1100, 720),
            ..Default::default()
        },
    )
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("agesk runs on macOS and Linux.");
