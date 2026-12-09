// SPDX-License-Identifier: GPL-3.0-only

//! Desktop widgets daemon (`--widgets`), stack edge-snapping, and D-Bus control.

use std::process::{Command as ProcessCommand, Stdio};

use cosmic::app;
use cosmic::iced::platform_specific::shell::commands::layer_surface::Layer;
use cosmic::iced::{Subscription, stream};
use futures::{SinkExt, StreamExt, channel::mpsc};

use crate::config::WidgetLayer;

const NAME: &str = "io.github.danielhanzs.CosmicExtAppletOrbit.Widgets";
const PATH: &str = "/io/github/danielhanzs/CosmicExtAppletOrbit/Widgets";
pub const SNAP_THRESHOLD: i32 = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    ToggleEdit,
    Sync,
    PopupOpen(bool),
}

struct WidgetsService {
    tx: mpsc::Sender<Command>,
}

#[zbus::interface(name = "io.github.danielhanzs.CosmicExtAppletOrbit.Widgets")]
impl WidgetsService {
    async fn toggle_edit(&mut self) {
        _ = self.tx.try_send(Command::ToggleEdit);
    }

    async fn sync(&mut self) {
        _ = self.tx.try_send(Command::Sync);
    }

    async fn set_popup_open(&mut self, open: bool) {
        _ = self.tx.try_send(Command::PopupOpen(open));
    }

    async fn ping(&self) -> bool {
        true
    }
}

pub fn to_wlr_layer(layer: WidgetLayer) -> Layer {
    match layer {
        WidgetLayer::Bottom => Layer::Bottom,
        WidgetLayer::Top => Layer::Top,
        WidgetLayer::Overlay => Layer::Overlay,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SafeInsets {
    pub top: i32,
    pub bottom: i32,
    pub left: i32,
    pub right: i32,
}

/// Computes non-autohide COSMIC panel/dock insets for `output_name` from an
/// already-loaded `CosmicPanelContainerConfig`.
pub fn panel_insets_from(
    panels: &cosmic::applet::cosmic_panel_config::CosmicPanelContainerConfig,
    output_name: &str,
) -> SafeInsets {
    use cosmic::applet::cosmic_panel_config::PanelAnchor;
    let configs: Vec<_> = if output_name.is_empty() {
        panels.config_list.iter().collect()
    } else {
        panels.configs_for_output(output_name)
    };
    let mut insets = SafeInsets::default();
    for p in configs {
        if p.autohide_enabled() {
            continue;
        }
        let thickness = (2 * p.padding_override.unwrap_or(4)
            + p.size.get_applet_icon_size_with_padding(false)
            + p.get_effective_anchor_gap()) as i32;
        match p.anchor {
            PanelAnchor::Top => insets.top += thickness,
            PanelAnchor::Bottom => insets.bottom += thickness,
            PanelAnchor::Left => insets.left += thickness,
            PanelAnchor::Right => insets.right += thickness,
        }
    }
    insets
}

/// Reads enabled non-autohide COSMIC panels/docks for the active output.
pub fn read_panel_insets(output_name: &str) -> SafeInsets {
    let panels = cosmic::applet::cosmic_panel_config::CosmicPanelContainerConfig::load()
        .unwrap_or_else(|(_, partial)| partial);
    panel_insets_from(&panels, output_name)
}

/// Clamps a stack's `(x, y)` inside the COSMIC safe work area with uniform `gap` edge inset.
pub fn clamp_stack_pos(
    screen: (u32, u32),
    insets: SafeInsets,
    gap: u16,
    width: u32,
    x: i32,
    y: i32,
) -> (i32, i32) {
    let sw = screen.0.max(640) as i32;
    let sh = screen.1.max(480) as i32;
    let g = gap as i32;
    let min_x = insets.left + g;
    let min_y = insets.top + g;
    let max_x = (sw - insets.right - width as i32 - g).max(min_x);
    let max_y = (sh - insets.bottom - 80 - g).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

/// The candidate nearest `v` within the snap threshold (the first of equals), or `v`.
fn snap_axis(v: i32, cands: impl IntoIterator<Item = i32>) -> i32 {
    cands
        .into_iter()
        .filter(|c| (v - c).abs() <= SNAP_THRESHOLD)
        .min_by_key(|c| (v - c).abs())
        .unwrap_or(v)
}

/// Magnetically snaps a stack's `(x, y)` to safe work-area edges (at `gap` inset) or sibling stacks.
pub fn snap_stack_pos(
    screen: (u32, u32),
    insets: SafeInsets,
    gap: u16,
    width: u32,
    x: i32,
    y: i32,
    others: &[(i32, i32, u32)],
) -> (i32, i32) {
    let sw = screen.0.max(640) as i32;
    let g = gap as i32;
    let w = width as i32;
    let left_edge = insets.left + g;
    let right_edge = (sw - insets.right - w - g).max(left_edge);
    let top_edge = insets.top + g;

    let sx = snap_axis(
        x,
        [left_edge, right_edge]
            .into_iter()
            .chain(others.iter().flat_map(|&(ox, _, ow)| [ox, ox + ow as i32 + g, ox - w - g])),
    );
    let sy = snap_axis(y, std::iter::once(top_edge).chain(others.iter().map(|&(_, oy, _)| oy)));

    clamp_stack_pos(screen, insets, gap, width, sx, sy)
}

pub fn subscription() -> Subscription<Command> {
    Subscription::run(|| {
        stream::channel(8, async |mut out| {
            let (tx, mut rx) = mpsc::channel(8);
            let served = async {
                let bus = crate::bus::session().await?;
                bus.object_server().at(PATH, WidgetsService { tx }).await?;
                // Not queued for: fails with `NameTaken` while another daemon has it.
                bus.request_name(NAME).await?;
                zbus::Result::Ok(())
            }
            .await;
            match served {
                Ok(()) => {}
                // Started while another was starting: one daemon draws the widgets, not two.
                Err(zbus::Error::NameTaken) => std::process::exit(0),
                Err(err) => tracing::warn!("desktop widgets bus unavailable: {err}"),
            }
            while let Some(cmd) = rx.next().await {
                _ = out.send(cmd).await;
            }
            futures::future::pending().await
        })
    })
}

/// One call to the daemon, waited for 600 ms at most: whether it answered.
fn try_call<B: zbus::zvariant::Type + serde::Serialize>(method: &str, body: &B) -> bool {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
        return false;
    };
    rt.block_on(async {
        let call = async {
            let bus = zbus::Connection::session().await?;
            bus.call_method(Some(NAME), PATH, Some(NAME), method, body).await?;
            zbus::Result::Ok(())
        };
        matches!(tokio::time::timeout(std::time::Duration::from_millis(600), call).await, Ok(Ok(())))
    })
}

/// Tells the `--widgets` daemon whether the applet's panel popup is currently open,
/// reusing Orbit's shared session D-Bus connection without spawning a thread/runtime.
pub async fn send_popup_open(open: bool) {
    let call = async {
        let bus = crate::bus::session().await?;
        bus.call_method(Some(NAME), PATH, Some(NAME), "SetPopupOpen", &(open,)).await?;
        zbus::Result::Ok(())
    };
    _ = tokio::time::timeout(std::time::Duration::from_millis(600), call).await;
}

fn spawn_daemon(open_edit: bool) {
    let Ok(exe) = std::env::current_exe() else {
        tracing::warn!("cannot determine current executable to launch widgets daemon");
        return;
    };
    let mut cmd = ProcessCommand::new(exe);
    cmd.env_remove("WAYLAND_SOCKET");
    // The applet's own connection to the compositor (see `workspaces::run`):
    // two processes on one would end it for both.
    cmd.env_remove("X_PRIVILEGED_WAYLAND_SOCKET");
    // The applet runs under forced tiny-skia inside cosmic-panel, but --widgets
    // talks directly to the compositor and needs full GPU rendering (`wgpu`).
    if crate::FORCED_TINY_SKIA.load(std::sync::atomic::Ordering::Relaxed) {
        cmd.env_remove("ICED_BACKEND");
    }
    cmd.arg("--widgets");
    if open_edit {
        cmd.arg("--edit");
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Err(err) = cmd.spawn() {
        tracing::warn!("failed to spawn desktop widgets daemon: {err}");
    }
}

/// Ensures the `--widgets` daemon is running; if `open_edit` is true, asks it to toggle the editor.
pub fn ensure_running(open_edit: bool) {
    std::thread::spawn(move || {
        if !try_call(if open_edit { "ToggleEdit" } else { "Ping" }, &()) {
            spawn_daemon(open_edit);
        }
    });
}

/// Entrypoint for `--widgets` (and optional `--edit`).
pub fn toggle_edit_or_run(open_edit: bool) -> cosmic::iced::Result {
    if try_call(if open_edit { "ToggleEdit" } else { "Sync" }, &()) {
        return Ok(());
    }

    let settings = app::Settings::default()
        .no_main_window(true)
        .is_daemon(true)
        .exit_on_close(false)
        .transparent(true)
        .client_decorations(false);

    app::run::<crate::app::App>(settings, crate::app::Flags::Widgets { open_edit })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_and_clamp_stack_edges_and_neighbors() {
        let screen = (3440, 1440);
        let insets = SafeInsets {
            top: 36,
            bottom: 44,
            left: 60,
            right: 0,
        };
        let gap = 8;
        let w = 380;

        // Snaps to left & top safe edges within SNAP_THRESHOLD.
        assert_eq!(snap_stack_pos(screen, insets, gap, w, 78, 52, &[]), (68, 44));

        // Snaps to right edge at exact gap inset.
        let right = 3440 - 380 - 8;
        assert_eq!(snap_stack_pos(screen, insets, gap, w, right - 10, 48, &[]), (right, 44));

        // Snaps right beside another stack with exact `gap` spacing.
        let neighbor = (right, 44, 380);
        assert_eq!(
            snap_stack_pos(screen, insets, gap, w, right - 380 - 8 + 12, 50, &[neighbor]),
            (right - 380 - 8, 44)
        );

        // Out-of-bounds values clamp strictly inside safe area (respecting Bottom panel).
        assert_eq!(
            clamp_stack_pos(screen, insets, gap, w, -50, 2000),
            (68, 1440 - 44 - 80 - 8)
        );
    }
}
