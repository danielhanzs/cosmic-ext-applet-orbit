// SPDX-License-Identifier: GPL-3.0-only

mod agent;
mod air;
mod alarms;
mod app;
mod apps;
mod audio;
mod autoscene;
mod balance;
mod backups;
mod bus;
mod calc;
mod calendar;
mod capture;
mod check;
mod checklist;
mod clipboard;
mod config;
mod ddc;
mod desktop;
mod dev;
mod displays;
mod flourish;
mod docker;
mod frost;
mod git;
mod habits;
#[cfg(test)]
mod headless;
mod homeassistant;
mod host;
mod i18n;
mod icons;
mod keyboard;
mod media;
mod moon;
mod notifications;
mod phone;
mod pomodoro;
mod profiles;
mod recent_files;
mod sky;
mod tilefx;
mod script;
mod services;
mod settings;
mod shortcut;
mod shift;
mod style;
mod swipe;
mod sys;
mod system;
mod tailscale;
mod tasks;
mod updates;
mod uptime;
mod usage;
mod weather;
mod weather_alerts;
mod widgets;
mod workspaces;

pub const APP_ID: &str = "io.github.danielhanzs.CosmicExtAppletOrbit";

pub(crate) static FORCED_TINY_SKIA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn main() -> cosmic::iced::Result {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "warn,cosmic_ext_applet_orbit=info".into()),
        )
        .init();
    if std::env::args().any(|a| a == "--check") {
        check::run();
        return Ok(());
    }
    // `--toggle`: opens or closes the popup of the Orbit on the panel.
    if std::env::args().any(|a| a == "--toggle") {
        std::process::exit(shortcut::send());
    }
    // `--settings [card]`: the settings window, on that card's page.
    let mut args = std::env::args().skip_while(|a| a != "--settings");
    if args.next().is_some() {
        return settings::run(args.next());
    }
    // `--widgets [--edit]`: desktop widgets daemon on layer-shell surfaces (GPU rendered).
    if std::env::args().any(|a| a == "--widgets") {
        let edit = std::env::args().any(|a| a == "--edit");
        return widgets::toggle_edit_or_run(edit);
    }
    // The panel's nested Wayland server gives applets no GPU access, so
    // wgpu would fall back to llvmpipe. Keep the applet in software while
    // the standalone settings window uses wgpu directly against the desktop.
    if std::env::var_os("ICED_BACKEND").is_none() {
        FORCED_TINY_SKIA.store(true, std::sync::atomic::Ordering::Relaxed);
        // SAFETY: before any thread is started.
        unsafe { std::env::set_var("ICED_BACKEND", "tiny-skia") };
    }
    exit_with_code_on_sigterm();
    cosmic::applet::run::<app::App>(app::Flags::Applet)
}

/// cosmic-panel only restarts an applet that exits with a code. Killed by a
/// signal there is none, and the panel tells its process manager to stop
/// it, racing the restart that manager has already begun: sometimes Orbit
/// comes back, sometimes it's gone until the next login (install.sh's
/// `pkill`, or anyone's `kill`). Exiting with 128 + SIGTERM, as a shell
/// reports it, takes the panel's crash path, which always restarts it.
/// When the panel itself stops Orbit (removed from the panel, logout) it
/// doesn't restart whatever the code.
fn exit_with_code_on_sigterm() {
    extern "C" fn on_sigterm(_: libc::c_int) {
        // SAFETY: _exit is async-signal-safe. Nothing is left to flush that
        // the default action (dying on the spot) would have flushed.
        unsafe { libc::_exit(128 + libc::SIGTERM) };
    }
    // SAFETY: still single-threaded, and the handler only calls _exit.
    unsafe { libc::signal(libc::SIGTERM, on_sigterm as *const () as libc::sighandler_t) };
}
