// SPDX-License-Identifier: GPL-3.0-only

//! Tiling of the active workspace on this panel's output, through COSMIC's
//! workspace protocol, as the tiling applet does it (adapted from
//! cosmic-ext-applet-quick-settings); the keyboard layout in use, through
//! its keyboard layout protocol; and open windows (toplevel list, activation,
//! closing, and one-shot thumbnail screencopy). One connection: the privileged
//! socket can be used once.
use std::{
    collections::HashMap,
    os::{
        fd::{FromRawFd, RawFd},
        unix::net::UnixStream,
    },
    sync::Mutex,
};

use cosmic::{
    cctk::{
        self,
        cosmic_protocols::{
            keyboard_layout::v1::client::zcosmic_keyboard_layout_v1::ZcosmicKeyboardLayoutV1,
            toplevel_info::v1::client::zcosmic_toplevel_handle_v1,
            workspace::v2::client::zcosmic_workspace_handle_v2::TilingState,
        },
        keyboard_layout::{KeyboardLayoutHandler, KeyboardLayoutState},
        screencopy::{
            CaptureFrame, CaptureOptions, CaptureSession, CaptureSource, FailureReason, Formats,
            Frame, ScreencopyFrameData, ScreencopyFrameDataExt, ScreencopyHandler,
            ScreencopySessionData, ScreencopySessionDataExt, ScreencopyState,
        },
        sctk::{
            self,
            output::{OutputHandler, OutputState},
            reexports::{
                calloop, calloop_wayland_source::WaylandSource,
                protocols::ext::{
                    foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1,
                    workspace::v1::client::ext_workspace_handle_v1,
                },
            },
            registry::{ProvidesRegistryState, RegistryState},
            seat::{Capability, SeatHandler, SeatState},
            shm::{Shm, ShmHandler, raw::RawPool},
        },
        toplevel_info::{ToplevelInfoHandler, ToplevelInfoState},
        toplevel_management::{ToplevelManagerHandler, ToplevelManagerState},
        wayland_client::{
            Connection, Proxy, QueueHandle, WEnum, delegate_noop,
            globals::registry_queue_init,
            protocol::{
                wl_buffer::WlBuffer, wl_keyboard::WlKeyboard, wl_output::WlOutput,
                wl_seat::WlSeat, wl_shm,
            },
        },
        workspace::{Workspace, WorkspaceHandler, WorkspaceState},
    },
    iced::{
        Subscription,
        futures::{self, SinkExt, channel::mpsc},
        stream,
    },
};

/// One currently open desktop window reported by the compositor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenWindow {
    pub id: String,
    pub title: String,
    pub app_id: String,
    pub active: bool,
}

/// Downscaled RGBA8 thumbnail of an open window.
#[derive(Clone, Debug)]
pub struct WindowThumb {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A workspace on this panel's output, and whether it tiles its windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Space {
    /// The compositor's for it, to switch it by.
    pub id: u32,
    pub name: String,
    pub tiling: bool,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    Ready(calloop::channel::Sender<Command>),
    /// Whether the active workspace tiles its windows.
    Tiling(bool),
    /// The workspaces on this output, in their order.
    Spaces(Vec<Space>),
    /// The keyboard layout in use, by its place in the list.
    Layout(usize),
    /// Current list of open windows.
    Windows(Vec<OpenWindow>),
    /// A newly captured thumbnail for an open window.
    WindowThumb(WindowThumb),
}

#[derive(Clone, Debug)]
pub enum Command {
    Tiling(bool),
    /// Tiling on or off for one workspace, by its id.
    SpaceTiling(u32, bool),
    /// The workspaces with no window yet, the new one among them, tiling
    /// or floating: what COSMIC's tiling applet does with new workspaces.
    EmptyTiling(bool),
    /// Switch to the layout at this place in the list.
    Layout(u32),
    /// Focus/activate a window by id.
    ActivateWindow(String),
    /// Request closing a window by id.
    CloseWindow(String),
    /// Capture one-shot thumbnails of the windows with these ids.
    CaptureWindows(Vec<String>),
}

pub fn subscription() -> Subscription<Event> {
    Subscription::run_with(std::any::TypeId::of::<Event>(), |_| {
        stream::channel(32, |mut output: mpsc::Sender<Event>| async move {
            let (tx, rx) = calloop::channel::channel();
            _ = output.send(Event::Ready(tx)).await;
            std::thread::spawn(move || {
                if let Err(err) = run(output, rx) {
                    tracing::warn!("workspace tracking stopped: {err}");
                }
            });
            futures::future::pending::<()>().await;
        })
    })
}

struct ThumbSessionData {
    session_data: ScreencopySessionData,
    window_id: String,
    /// A frame asked for already: a second one on a session is a protocol
    /// error, which ends the whole connection.
    asked: std::sync::atomic::AtomicBool,
}

impl ScreencopySessionDataExt for ThumbSessionData {
    fn screencopy_session_data(&self) -> &ScreencopySessionData {
        &self.session_data
    }
}

struct ThumbFrameData {
    frame_data: ScreencopyFrameData,
    window_id: String,
    pool: Mutex<RawPool>,
    buffer: WlBuffer,
    size: (u32, u32),
    format: wl_shm::Format,
}

/// The compositor keeps a pool's memory (a window's worth) as long as a
/// buffer of it lives: gone with the frame, however that ends.
impl Drop for ThumbFrameData {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

impl ScreencopyFrameDataExt for ThumbFrameData {
    fn screencopy_frame_data(&self) -> &ScreencopyFrameData {
        &self.frame_data
    }
}

struct State {
    qh: QueueHandle<State>,
    registry_state: RegistryState,
    output_state: OutputState,
    workspace_state: WorkspaceState,
    seat_state: SeatState,
    shm_state: Shm,
    keyboard_layout_state: KeyboardLayoutState,
    toplevel_info_state: ToplevelInfoState,
    toplevel_manager_state: Option<ToplevelManagerState>,
    screencopy_state: ScreencopyState,
    keyboard: Option<(WlSeat, WlKeyboard, ZcosmicKeyboardLayoutV1)>,
    /// Active one-shot capture sessions keyed by window id.
    captures: HashMap<String, CaptureSession>,
    /// Those still to capture: one at a time, or the compositor reads every
    /// window back in one go and the whole screen stalls for it.
    queue: std::collections::VecDeque<(String, ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1)>,
    /// The output this panel is on, by name, and once known.
    output_name: String,
    output: Option<WlOutput>,
    tx: mpsc::Sender<Event>,
    last: Option<bool>,
    last_spaces: Vec<Space>,
    last_windows: Vec<OpenWindow>,
}

fn toplevel_id(info: &cctk::toplevel_info::ToplevelInfo) -> String {
    if !info.identifier.is_empty() {
        info.identifier.clone()
    } else {
        format!("wl-{}", info.foreign_toplevel.id().protocol_id())
    }
}

impl State {
    fn active(&self) -> Option<&Workspace> {
        self.workspace_state.workspace_groups().find_map(|group| {
            if self.output.as_ref().is_some_and(|o| !group.outputs.contains(o)) {
                return None;
            }
            group
                .workspaces
                .iter()
                .filter_map(|handle| self.workspace_state.workspace_info(handle))
                .find(|w| w.state.contains(ext_workspace_handle_v1::State::Active))
        })
    }

    /// The workspaces of this output's groups.
    fn here(&self) -> impl Iterator<Item = &Workspace> {
        self.workspace_state
            .workspace_groups()
            .filter(|group| self.output.as_ref().is_none_or(|o| group.outputs.contains(o)))
            .flat_map(|group| group.workspaces.iter())
            .filter_map(|handle| self.workspace_state.workspace_info(handle))
    }

    fn report(&mut self) {
        let tiles = |w: &Workspace| w.tiling.is_some_and(|t| matches!(t, WEnum::Value(TilingState::TilingEnabled)));
        let tiling = self.active().filter(|w| w.tiling.is_some()).map(tiles);
        if let Some(tiling) = tiling.filter(|t| Some(*t) != self.last) {
            self.last = Some(tiling);
            _ = futures::executor::block_on(self.tx.send(Event::Tiling(tiling)));
        }
        let spaces: Vec<Space> = self
            .here()
            .filter(|w| w.cosmic_handle.is_some())
            .map(|w| Space {
                id: w.handle.id().protocol_id(),
                name: w.name.clone(),
                tiling: tiles(w),
                active: w.state.contains(ext_workspace_handle_v1::State::Active),
            })
            .collect();
        if spaces != self.last_spaces {
            self.last_spaces = spaces.clone();
            _ = futures::executor::block_on(self.tx.send(Event::Spaces(spaces)));
        }
    }

    fn report_windows(&mut self) {
        let mut windows: Vec<OpenWindow> = self
            .toplevel_info_state
            .toplevels()
            .filter(|info| !info.title.is_empty() || !info.app_id.is_empty())
            .filter(|info| !info.app_id.eq_ignore_ascii_case(crate::APP_ID))
            .map(|info| OpenWindow {
                id: toplevel_id(info),
                title: if info.title.is_empty() { info.app_id.clone() } else { info.title.clone() },
                app_id: info.app_id.clone(),
                active: info.state.contains(&zcosmic_toplevel_handle_v1::State::Activated),
            })
            .collect();
        // Keep activated window first, then stable order.
        windows.sort_by_key(|w| !w.active);
        if windows != self.last_windows {
            self.last_windows = windows.clone();
            _ = futures::executor::block_on(self.tx.send(Event::Windows(windows)));
        }
    }

    fn activate_window(&self, id: &str) {
        let Some(mgr) = &self.toplevel_manager_state else { return };
        let Some(seat) = self.seat_state.seats().next() else { return };
        if let Some(info) = self.toplevel_info_state.toplevels().find(|t| toplevel_id(t) == id)
            && let Some(cosmic_handle) = &info.cosmic_toplevel
        {
            mgr.manager.activate(cosmic_handle, &seat);
        }
    }

    fn close_window(&self, id: &str) {
        let Some(mgr) = &self.toplevel_manager_state else { return };
        if let Some(info) = self.toplevel_info_state.toplevels().find(|t| toplevel_id(t) == id)
            && let Some(cosmic_handle) = &info.cosmic_toplevel
        {
            mgr.manager.close(cosmic_handle);
        }
    }

    fn capture_windows(&mut self, ids: Vec<String>) {
        // One still under way is asked again: it may never have answered.
        self.captures.clear();
        self.queue = self
            .toplevel_info_state
            .toplevels()
            .map(|info| (toplevel_id(info), info.foreign_toplevel.clone()))
            .filter(|(id, _)| ids.contains(id))
            // ponytail: sixteen at a go; the rest with the next asking.
            .take(16)
            .collect();
        self.capture_next();
    }

    // ponytail: one that never answers (neither ready nor failed) holds the
    // queue until the windows are asked again; a deadline, if a compositor does that.
    fn capture_next(&mut self) {
        while let Some((window_id, handle)) = self.queue.pop_front() {
            if let Ok(session) = self.screencopy_state.capturer().create_session(
                &CaptureSource::Toplevel(handle),
                CaptureOptions::empty(),
                &self.qh,
                ThumbSessionData {
                    session_data: ScreencopySessionData::default(),
                    window_id: window_id.clone(),
                    asked: Default::default(),
                },
            ) {
                self.captures.insert(window_id, session);
                return;
            }
        }
    }

    /// A capture over, well or not: the next one's turn.
    fn captured(&mut self, id: &str) {
        if self.captures.remove(id).is_some() {
            self.capture_next();
        }
    }

    fn set_layout(&self, group: u32) {
        if let Some((_, _, layout)) = &self.keyboard {
            layout.set_group(group);
        }
    }

    fn set_tiling(&mut self, tiling: bool) {
        let Some(handle) = self.active().and_then(|w| w.cosmic_handle.clone()) else {
            return;
        };
        self.tile(&[handle], tiling);
    }

    fn set_space_tiling(&mut self, id: u32, tiling: bool) {
        let handles: Vec<_> = self.here().filter(|w| w.handle.id().protocol_id() == id).filter_map(|w| w.cosmic_handle.clone()).collect();
        self.tile(&handles, tiling);
    }

    /// Every workspace no window is on, on every output.
    fn set_empty_tiling(&mut self, tiling: bool) {
        let used: Vec<_> = self.toplevel_info_state.toplevels().flat_map(|t| t.workspace.iter().cloned()).collect();
        let handles: Vec<_> = self
            .workspace_state
            .workspace_groups()
            .flat_map(|group| group.workspaces.iter())
            .filter(|handle| !used.contains(handle))
            .filter_map(|handle| self.workspace_state.workspace_info(handle))
            .filter_map(|w| w.cosmic_handle.clone())
            .collect();
        self.tile(&handles, tiling);
    }

    fn tile(&self, handles: &[cctk::cosmic_protocols::workspace::v2::client::zcosmic_workspace_handle_v2::ZcosmicWorkspaceHandleV2], tiling: bool) {
        if handles.is_empty() {
            return;
        }
        for handle in handles {
            handle.set_tiling_state(if tiling { TilingState::TilingEnabled } else { TilingState::FloatingOnly });
        }
        if let Ok(manager) = self.workspace_state.workspace_manager().get() {
            manager.commit();
        }
    }
}

/// True only when `fd` is an open Unix domain socket (never touches or closes unrelated FDs).
fn is_unix_socket(fd: RawFd) -> bool {
    let mut domain: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: `domain` and `len` are valid stack pointers for `getsockopt`.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_DOMAIN,
            (&raw mut domain).cast(),
            &raw mut len,
        )
    };
    rc == 0 && domain == libc::AF_UNIX
}

fn run(
    tx: mpsc::Sender<Event>,
    rx: calloop::channel::Channel<Command>,
) -> Result<(), Box<dyn std::error::Error>> {
    // The real compositor, not the panel's, which applets live in.
    let socket = std::env::var("X_PRIVILEGED_WAYLAND_SOCKET")
        .ok()
        .and_then(|fd| fd.parse::<RawFd>().ok())
        .filter(|&fd| is_unix_socket(fd))
        .map(|fd| unsafe { UnixStream::from_raw_fd(fd) })
        // A copy that closes on exec, the one handed down closed: no
        // program started from here (the widgets, an app launched) gets it.
        .and_then(|socket| socket.try_clone().ok());
    let conn = match socket.and_then(|socket| Connection::from_socket(socket).ok()) {
        Some(conn) => conn,
        None => Connection::connect_to_env()?,
    };
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh = event_queue.handle();
    let mut event_loop = calloop::EventLoop::<State>::try_new()?;
    WaylandSource::new(conn, event_queue)
        .insert(event_loop.handle())
        .map_err(|err| err.error)?;
    event_loop
        .handle()
        .insert_source(rx, |event, (), state| {
            match event {
                calloop::channel::Event::Msg(Command::Tiling(tiling)) => state.set_tiling(tiling),
                calloop::channel::Event::Msg(Command::SpaceTiling(id, tiling)) => state.set_space_tiling(id, tiling),
                calloop::channel::Event::Msg(Command::EmptyTiling(tiling)) => state.set_empty_tiling(tiling),
                calloop::channel::Event::Msg(Command::Layout(group)) => state.set_layout(group),
                calloop::channel::Event::Msg(Command::ActivateWindow(id)) => state.activate_window(&id),
                calloop::channel::Event::Msg(Command::CloseWindow(id)) => state.close_window(&id),
                calloop::channel::Event::Msg(Command::CaptureWindows(ids)) => state.capture_windows(ids),
                calloop::channel::Event::Closed => {}
            }
        })
        .map_err(|err| err.error)?;

    let registry_state = RegistryState::new(&globals);
    let shm_state = Shm::bind(&globals, &qh)?;
    let screencopy_state = ScreencopyState::new(&globals, &qh);
    // Not `new`: it panics where the compositor has no list of windows.
    let toplevel_info_state = ToplevelInfoState::try_new(&registry_state, &qh).ok_or("no toplevel list")?;
    let toplevel_manager_state = ToplevelManagerState::try_new(&registry_state, &qh);
    let mut state = State {
        qh: qh.clone(),
        output_state: OutputState::new(&globals, &qh),
        workspace_state: WorkspaceState::new(&registry_state, &qh),
        seat_state: SeatState::new(&globals, &qh),
        shm_state,
        keyboard_layout_state: KeyboardLayoutState::new(&registry_state, &qh),
        toplevel_info_state,
        toplevel_manager_state,
        screencopy_state,
        keyboard: None,
        captures: HashMap::new(),
        queue: Default::default(),
        registry_state,
        output_name: std::env::var("COSMIC_PANEL_OUTPUT").unwrap_or_default(),
        output: None,
        tx,
        last: None,
        last_spaces: Vec::new(),
        last_windows: Vec::new(),
    };
    loop {
        event_loop.dispatch(None, &mut state)?;
    }
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm_state
    }
}

impl ToplevelInfoHandler for State {
    fn toplevel_info_state(&mut self) -> &mut ToplevelInfoState {
        &mut self.toplevel_info_state
    }

    fn new_toplevel(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
    ) {
        self.report_windows();
    }

    fn update_toplevel(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
    ) {
        self.report_windows();
    }

    fn toplevel_closed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
    ) {
        self.report_windows();
    }

    fn info_done(&mut self, _: &Connection, _: &QueueHandle<Self>) {
        self.report_windows();
    }
}

impl ToplevelManagerHandler for State {
    fn toplevel_manager_state(&mut self) -> &mut ToplevelManagerState {
        self.toplevel_manager_state.as_mut().expect("toplevel manager")
    }

    fn capabilities(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: Vec<WEnum<cctk::cosmic_protocols::toplevel_management::v1::client::zcosmic_toplevel_manager_v1::ZcosmicToplelevelManagementCapabilitiesV1>>,
    ) {
    }
}

impl ScreencopyHandler for State {
    fn screencopy_state(&mut self) -> &mut ScreencopyState {
        &mut self.screencopy_state
    }

    fn init_done(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        session: &CaptureSession,
        formats: &Formats,
    ) {
        let Some(sdata) = session.data::<ThumbSessionData>() else { return };
        if sdata.asked.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let (width, height) = formats.buffer_size;
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            self.captured(&sdata.window_id);
            return;
        }
        let format = [
            wl_shm::Format::Abgr8888,
            wl_shm::Format::Xbgr8888,
            wl_shm::Format::Argb8888,
            wl_shm::Format::Xrgb8888,
        ]
        .into_iter()
        .find(|f| formats.shm_formats.contains(f))
        .unwrap_or(wl_shm::Format::Abgr8888);

        let Ok(mut pool) = RawPool::new(width as usize * height as usize * 4, &self.shm_state) else {
            self.captured(&sdata.window_id);
            return;
        };
        let wl_buffer = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            width as i32 * 4,
            format,
            (),
            qh,
        );
        session.capture(
            &wl_buffer,
            &[],
            qh,
            ThumbFrameData {
                frame_data: ScreencopyFrameData::default(),
                window_id: sdata.window_id.clone(),
                pool: Mutex::new(pool),
                buffer: wl_buffer.clone(),
                size: (width, height),
                format,
            },
        );
    }

    fn stopped(&mut self, _: &Connection, _: &QueueHandle<Self>, session: &CaptureSession) {
        if let Some(sdata) = session.data::<ThumbSessionData>() {
            self.captured(&sdata.window_id);
        }
    }

    fn ready(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        capture_frame: &CaptureFrame,
        _: Frame,
    ) {
        let Some(data) = capture_frame.data::<ThumbFrameData>() else { return };
        let window_id = data.window_id.clone();
        data.buffer.destroy();
        self.captured(&window_id);
        let (w, h) = data.size;
        let format = data.format;
        let raw = {
            let Ok(mut pool) = data.pool.lock() else { return };
            let bytes = pool.mmap();
            let expected = (w as usize) * (h as usize) * 4;
            if bytes.len() < expected {
                return;
            }
            bytes[..expected].to_vec()
        };
        let mut tx = self.tx.clone();
        // Downscale off the Wayland dispatch thread so we never stall events.
        std::thread::spawn(move || {
            let thumb = build_thumbnail(window_id, w, h, format, raw);
            if let Some(thumb) = thumb {
                _ = futures::executor::block_on(tx.send(Event::WindowThumb(thumb)));
            }
        });
    }

    fn failed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        capture_frame: &CaptureFrame,
        _: WEnum<FailureReason>,
    ) {
        if let Some(data) = capture_frame.data::<ThumbFrameData>() {
            data.buffer.destroy();
            self.captured(&data.window_id);
        }
    }
}

/// Converts a raw SHM frame (RGBA/RGBX/BGRA/BGRX) into a compact RGBA8 thumbnail (max 280px wide).
fn build_thumbnail(id: String, w: u32, h: u32, format: wl_shm::Format, mut raw: Vec<u8>) -> Option<WindowThumb> {
    let swap_rb = matches!(format, wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888);
    let opaque = matches!(format, wl_shm::Format::Xbgr8888 | wl_shm::Format::Xrgb8888);
    if swap_rb || opaque {
        for px in raw.chunks_exact_mut(4) {
            if swap_rb {
                px.swap(0, 2);
            }
            if opaque {
                px[3] = 255;
            }
        }
    }
    let out = crate::clipboard::fit(image::RgbaImage::from_raw(w, h, raw)?, (280, 180));
    Some(WindowThumb { id, width: out.width(), height: out.height(), rgba: out.into_raw() })
}

impl WorkspaceHandler for State {
    fn workspace_state(&mut self) -> &mut WorkspaceState {
        &mut self.workspace_state
    }

    fn done(&mut self) {
        self.report();
    }
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: WlOutput) {
        let name = self.output_state.info(&output).and_then(|i| i.name);
        if name.as_deref() == Some(self.output_name.as_str()) {
            self.output = Some(output);
            self.report();
        }
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    sctk::registry_handlers![OutputState, SeatState];
}

impl KeyboardLayoutHandler for State {
    fn group(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlKeyboard, _: &ZcosmicKeyboardLayoutV1, group: u32) {
        _ = futures::executor::block_on(self.tx.send(Event::Layout(group as usize)));
    }
}

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}

    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: WlSeat, capability: Capability) {
        if capability != Capability::Keyboard || self.keyboard.is_some() {
            return;
        }
        let keyboard = seat.get_keyboard(qh, ());
        match self.keyboard_layout_state.get_keyboard_layout(&keyboard, qh) {
            Some(layout) => self.keyboard = Some((seat, keyboard, layout)),
            None => keyboard.release(),
        }
    }

    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: WlSeat, capability: Capability) {
        if capability == Capability::Keyboard {
            self.drop_keyboard(&seat);
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: WlSeat) {
        self.drop_keyboard(&seat);
    }
}

impl State {
    fn drop_keyboard(&mut self, seat: &WlSeat) {
        if let Some((_, keyboard, layout)) = self.keyboard.take_if(|(s, _, _)| s == seat) {
            layout.destroy();
            keyboard.release();
        }
    }
}

/// Made-up open windows for preview/demo screenshots (never leaks real windows).
pub fn preview_windows() -> Vec<OpenWindow> {
    vec![
        OpenWindow {
            id: "demo-1".into(),
            title: "src/app.rs — Editor".into(),
            app_id: "com.system76.CosmicEdit".into(),
            active: true,
        },
        OpenWindow {
            id: "demo-2".into(),
            title: "Orbit Docs — Browser".into(),
            app_id: "org.mozilla.firefox".into(),
            active: false,
        },
        OpenWindow {
            id: "demo-3".into(),
            title: "cargo test — Terminal".into(),
            app_id: "com.system76.CosmicTerm".into(),
            active: false,
        },
        OpenWindow {
            id: "demo-4".into(),
            title: "Pictures — Files".into(),
            app_id: "com.system76.CosmicFiles".into(),
            active: false,
        },
    ]
}

/// Synthetic mini-window RGBA thumbnails for `preview_windows()`.
pub fn preview_thumbs() -> Vec<WindowThumb> {
    const W: u32 = 260;
    const H: u32 = 156;
    let (w, h) = (W, H);
    fn rect(buf: &mut [u8], x0: u32, y0: u32, rw: u32, rh: u32, rgba: [u8; 4]) {
        let (w, h) = (W, H);
        for y in y0..y0.saturating_add(rh).min(h) {
            for x in x0..x0.saturating_add(rw).min(w) {
                let i = ((y * w + x) * 4) as usize;
                buf[i..i + 4].copy_from_slice(&rgba);
            }
        }
    }

    // 1. Dark code editor
    let mut b1 = vec![0u8; (w * h * 4) as usize];
    rect(&mut b1, 0, 0, w, h, [24, 27, 34, 255]);
    rect(&mut b1, 0, 0, w, 18, [34, 38, 48, 255]);
    rect(&mut b1, 0, 18, 54, h - 18, [29, 33, 42, 255]);
    rect(&mut b1, 10, 28, 34, 6, [111, 211, 168, 220]);
    for i in 0..5u32 {
        rect(&mut b1, 10, 42 + i * 12, 28 + (i % 3) * 6, 5, [130, 140, 160, 140]);
    }
    let code_colors = [[111, 211, 168, 255], [125, 211, 252, 255], [244, 114, 182, 255], [251, 191, 36, 255]];
    for i in 0..9u32 {
        let indent = (i % 3) * 14;
        rect(&mut b1, 68 + indent, 28 + i * 13, 46 + (i * 19) % 90, 6, code_colors[(i as usize) % 4]);
    }

    // 2. Light browser page
    let mut b2 = vec![0u8; (w * h * 4) as usize];
    rect(&mut b2, 0, 0, w, h, [242, 244, 248, 255]);
    rect(&mut b2, 0, 0, w, 22, [224, 228, 236, 255]);
    rect(&mut b2, 46, 5, 168, 12, [255, 255, 255, 255]);
    rect(&mut b2, 24, 34, 212, 42, [47, 143, 107, 255]);
    rect(&mut b2, 36, 46, 110, 10, [255, 255, 255, 230]);
    rect(&mut b2, 36, 60, 150, 6, [220, 248, 236, 200]);
    rect(&mut b2, 24, 88, 100, 52, [255, 255, 255, 255]);
    rect(&mut b2, 136, 88, 100, 52, [255, 255, 255, 255]);

    // 3. Dark terminal
    let mut b3 = vec![0u8; (w * h * 4) as usize];
    rect(&mut b3, 0, 0, w, h, [18, 20, 24, 255]);
    rect(&mut b3, 0, 0, w, 18, [30, 33, 38, 255]);
    for i in 0..8u32 {
        rect(&mut b3, 12, 28 + i * 14, 18, 6, [111, 211, 168, 255]);
        rect(&mut b3, 36, 28 + i * 14, 70 + (i * 29) % 120, 6, [215, 222, 230, 200]);
    }

    // 4. File manager grid
    let mut b4 = vec![0u8; (w * h * 4) as usize];
    rect(&mut b4, 0, 0, w, h, [32, 35, 40, 255]);
    rect(&mut b4, 0, 0, w, 20, [42, 46, 54, 255]);
    rect(&mut b4, 0, 20, 60, h - 20, [26, 29, 34, 255]);
    for r in 0..2u32 {
        for c in 0..3u32 {
            rect(&mut b4, 76 + c * 58, 34 + r * 54, 42, 34, [96, 178, 226, 235]);
            rect(&mut b4, 76 + c * 58, 72 + r * 54, 38, 5, [190, 198, 210, 160]);
        }
    }

    vec![
        WindowThumb { id: "demo-1".into(), width: w, height: h, rgba: b1 },
        WindowThumb { id: "demo-2".into(), width: w, height: h, rgba: b2 },
        WindowThumb { id: "demo-3".into(), width: w, height: h, rgba: b3 },
        WindowThumb { id: "demo-4".into(), width: w, height: h, rgba: b4 },
    ]
}

sctk::delegate_output!(State);
sctk::delegate_registry!(State);
sctk::delegate_shm!(State);
sctk::delegate_seat!(State);
cctk::delegate_workspace!(State);
cctk::delegate_keyboard_layout!(State);
cctk::delegate_toplevel_info!(State);
cctk::delegate_toplevel_manager!(State);
cctk::delegate_screencopy!(State);
// Keys go to windows, not here: only the layout's group is wanted.
delegate_noop!(State: ignore WlKeyboard);
delegate_noop!(State: ignore WlBuffer);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_becomes_rgba_whatever_its_order() {
        // One pixel, blue first as Xrgb8888 has it in memory, its unused byte zero.
        let thumb = build_thumbnail("w".into(), 1, 1, wl_shm::Format::Xrgb8888, vec![30, 20, 10, 0]).unwrap();
        assert_eq!((thumb.width, thumb.height, thumb.rgba), (1, 1, vec![10, 20, 30, 255]));
        // Already red first, and its alpha its own.
        let thumb = build_thumbnail("w".into(), 1, 1, wl_shm::Format::Abgr8888, vec![10, 20, 30, 40]).unwrap();
        assert_eq!(thumb.rgba, [10, 20, 30, 40]);
        // A big one is brought down to the tile's size; too few bytes is no picture.
        let big = build_thumbnail("w".into(), 560, 360, wl_shm::Format::Abgr8888, vec![0; 560 * 360 * 4]).unwrap();
        assert_eq!((big.width, big.height), (280, 180));
        assert!(build_thumbnail("w".into(), 2, 2, wl_shm::Format::Abgr8888, vec![0; 4]).is_none());
    }

    #[test]
    fn unix_socket_check_distinguishes_sockets_from_other_fds() {
        use std::os::fd::AsRawFd;
        let (a, _b) = UnixStream::pair().unwrap();
        assert!(is_unix_socket(a.as_raw_fd()));
        let file = std::fs::File::open("/dev/null").unwrap();
        assert!(!is_unix_socket(file.as_raw_fd()));
        assert!(!is_unix_socket(-1));
    }
}
