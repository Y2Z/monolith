#![cfg_attr(
    all(feature = "gui", not(feature = "cli")),
    windows_subsystem = "windows"
)]

#[cfg(feature = "cli")]
mod cli;
#[cfg(feature = "gui")]
mod gui;

#[cfg(all(feature = "gui", feature = "cli"))]
fn has_display() -> bool {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        true
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
            || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
    }
}

#[cfg(all(feature = "gui", feature = "cli"))]
fn has_cli_args() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::env::args_os()
            .skip(1)
            .any(|arg| arg.to_str().is_none_or(|s| !s.starts_with("-psn_")))
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::args_os().nth(1).is_some()
    }
}

#[cfg(feature = "gui")]
fn run_gui() {
    if let Err(error) = gui::run() {
        monolith::core::print_error_message(&format!("Error: {}", error));
        std::process::exit(1);
    }
}

fn main() {
    #[cfg(all(feature = "gui", feature = "cli"))]
    {
        if !has_cli_args() && has_display() {
            run_gui();
        } else {
            cli::run();
        }
    }
    #[cfg(all(feature = "gui", not(feature = "cli")))]
    {
        run_gui();
    }
    #[cfg(all(feature = "cli", not(feature = "gui")))]
    {
        cli::run();
    }
    #[cfg(not(any(feature = "cli", feature = "gui")))]
    {
        monolith::core::print_error_message(
            "Error: this build of monolith has neither CLI nor GUI support",
        );
        std::process::exit(1);
    }
}
