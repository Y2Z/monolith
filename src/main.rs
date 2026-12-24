#![cfg_attr(
    all(feature = "gui", not(feature = "cli")),
    windows_subsystem = "windows"
)]

#[cfg(feature = "cli")]
mod cli;
#[cfg(any(feature = "cli", feature = "gui"))]
mod config;
#[cfg(feature = "gui")]
mod gui;

#[cfg(all(feature = "gui", feature = "cli"))]
pub(crate) fn has_display() -> bool {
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

#[cfg(feature = "gui")]
pub(crate) fn run_gui(config: config::Config, archives: Vec<String>) {
    if let Err(error) = gui::run(config, archives) {
        monolith::core::print_error_message(&format!("Error: {}", error));
        std::process::exit(1);
    }
}

fn main() {
    #[cfg(feature = "cli")]
    {
        cli::run();
    }
    #[cfg(all(feature = "gui", not(feature = "cli")))]
    {
        let config = match config::load_default() {
            Ok(config) => config,
            Err(error) => {
                monolith::core::print_error_message(&format!("Error: {}", error));
                config::Config::default()
            }
        };
        run_gui(config, vec![]);
    }
    #[cfg(not(any(feature = "cli", feature = "gui")))]
    {
        monolith::core::print_error_message(
            "Error: this build of monolith has neither CLI nor GUI support",
        );
        std::process::exit(1);
    }
}
