// SPDX-License-Identifier: GPL-3.0-only

//! The pages behind the tiles' arrows, and the password prompt.

use super::*;

impl App {
    pub(super) fn page_header(&self, title: &str, toggle: Option<(bool, fn(bool) -> Message)>) -> Element<'_, Message> {
        let mut row = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(button::icon(icon::from_name("go-previous-symbolic")).class(style::card_button()).padding(8).on_press(Message::Page(Page::Main)))
            .push(text::title4(title.to_string()).width(Length::Fill));
        if let Some((on, message)) = toggle {
            row = row.push(widget::toggler(on).on_toggle(message));
        }
        row.padding([0, 14]).into()
    }

    /// A row on a page: running the popup's full width, square, the way
    /// COSMIC's own applets highlight theirs, its content `INSET` in.
    pub(super) fn item(
        &self,
        icon_handle: icon::Handle,
        title: impl Into<String>,
        subtitle: Option<String>,
        checked: bool,
        message: Option<Message>,
    ) -> Element<'static, Message> {
        menu_row(item_body(icon_handle, title.into(), subtitle, checked), INSET, message)
    }

    /// The same inside a card, whose rounded corners its highlight follows.
    pub(super) fn card_item(
        &self,
        icon_handle: icon::Handle,
        title: impl Into<String>,
        subtitle: Option<String>,
        checked: bool,
        message: Option<Message>,
    ) -> Element<'static, Message> {
        self.card_item_styled(icon_handle, title, subtitle, checked, false, message)
    }

    /// Card item with optional pre-hovered (Enter-selected) visual highlight.
    pub(super) fn card_item_styled(
        &self,
        icon_handle: icon::Handle,
        title: impl Into<String>,
        subtitle: Option<String>,
        checked: bool,
        highlighted: bool,
        message: Option<Message>,
    ) -> Element<'static, Message> {
        button::custom(item_body(icon_handle, title.into(), subtitle, checked))
            .class(if highlighted { style::active_hover() } else { theme::Button::MenuItem })
            .padding([8, 10])
            .width(Length::Fill)
            .on_press_maybe(message)
            .into()
    }

    /// COSMIC Settings, on its page for this, named the way COSMIC's own
    /// applets name it ("Bluetooth settings…"). Like theirs, it sits under a
    /// divider as a square menu row running the popup's full width, so it
    /// stays outside the page's padding.
    fn more(&self, label: &'static str, page: &'static [&'static str]) -> Element<'_, Message> {
        widget::Column::new()
            .push(container(widget::divider::horizontal::default()).padding([4, 14, 4, 14]))
            .push(
                button::custom(text::body(label))
                    .class(theme::Button::AppletMenu)
                    .padding([10, 24])
                    .width(Length::Fill)
                    .on_press(Message::Spawn("cosmic-settings", page)),
            )
            .push(widget::space().height(8))
            .into()
    }

    /// `slide` is how far it still has to come in from the side.
    pub(super) fn sub_page(&self, slide: f32) -> Element<'_, Message> {
        let mut column = widget::Column::new().spacing(4);
        // The link to COSMIC Settings, below the padded part.
        let mut footer: Option<(&'static str, &'static [&'static str])> = None;
        match self.page {
            Page::Wifi => {
                column = column.push(self.page_header(T.wifi, Some((self.net.wifi_enabled, Message::SetWifi))));
                if self.net.wifi_enabled {
                    // As COSMIC's network applet lays it out: the network in
                    // use on its own, with its address and "Connected" at the
                    // right (a click opens its details), then a divider and
                    // the others.
                    if let Some(ap) = self.net.access_points.iter().find(|ap| ap.active) {
                        // The address is the primary connection's: only this
                        // network's while nothing wired comes first.
                        let address = self
                            .details
                            .as_ref()
                            .filter(|d| self.net.primary.as_ref().is_some_and(|p| !p.wired && p.name == d.name))
                            .and_then(|d| d.ipv4.as_deref())
                            .map(|ip| ip.split('/').next().unwrap_or(ip).to_string());
                        column = column.push(status_row(
                            named(wifi_icon(ap.strength)),
                            wifi_name(ap),
                            address,
                            Some(T.connected),
                            Some(Message::Page(Page::Network)),
                        ));
                        column = column.push(container(widget::divider::horizontal::default()).padding([4, 14]));
                    }
                    // While it looks for networks, the spinner COSMIC's own
                    // apps (the Store) show.
                    let mut head =
                        widget::Row::new().spacing(8).height(Length::Fixed(20.0)).align_y(Alignment::Center).push(text::heading(T.available_networks).width(Length::Fill));
                    if self.prefs.animate && self.scanned.is_some_and(|at| at.elapsed() < SCAN) {
                        head = head.push(widget::progress_bar::indeterminate_circular().size(16.0));
                    }
                    column = column.push(container(head).padding([4, INSET]));
                    for ap in self.net.access_points.iter().filter(|ap| !ap.active) {
                        let message = self.net.wifi_device.as_ref().map(|_| Message::Join(ap.clone()));
                        column = column.push(self.item(named(wifi_icon(ap.strength)), wifi_name(ap), None, false, message));
                    }
                }
                footer = Some((T.network_settings, &["wireless"]));
            }
            Page::Bluetooth => {
                column = column.push(self.page_header(T.bluetooth, Some((self.bt.powered, Message::SetBluetooth))));
                // As on the Wi-Fi page: the paired ones, "Connected" at the
                // right of those in use, then a divider and the others. The
                // paired ones stay while it's off, as in COSMIC's applet: a
                // click turns it on to connect.
                for device in &self.bt.devices {
                    column = column.push(status_row(
                        named(&format!("{}-symbolic", device.icon)),
                        device.name.clone(),
                        device.battery.filter(|_| device.connected).map(|b| format!("{b}%")),
                        device.connected.then_some(T.connected),
                        self.bt.adapter.as_ref().map(|_| Message::BtConnect(device.path.clone(), !device.connected)),
                    ));
                    // A headset: music in high quality, or calls with its microphone.
                    if let Some(card) = self.bt_cards.iter().find(|c| device.connected && c.of(device.path.as_str())) {
                        let pick = |label: &'static str, on: bool, profile: &String| -> Element<'static, Message> {
                            let b = if on { button::suggested(label) } else { button::standard(label) };
                            b.on_press(Message::BtProfile(card.name.clone(), profile.clone())).into()
                        };
                        column = column.push(
                            widget::Row::new()
                                .spacing(6)
                                .padding([0, INSET, 4, INSET + 32])
                                .push(pick(T.music, !card.calling, &card.music))
                                .push(pick(T.calls, card.calling, &card.calls)),
                        );
                    }
                }
                if self.bt.powered {
                    if !self.bt.devices.is_empty() {
                        column = column.push(container(widget::divider::horizontal::default()).padding([4, 14]));
                    }
                    // Others near, to pair with a click; a spinner while it looks.
                    let mut head =
                        widget::Row::new().spacing(8).height(Length::Fixed(20.0)).align_y(Alignment::Center).push(text::heading(T.other_devices).width(Length::Fill));
                    if self.bt.discovering && self.prefs.animate {
                        head = head.push(widget::progress_bar::indeterminate_circular().size(16.0));
                    }
                    column = column.push(container(head).padding([4, INSET]));
                    for device in &self.bt.found {
                        let pairing = self.bt_pairing.as_ref() == Some(&device.path);
                        column = column.push(status_row(
                            named(&format!("{}-symbolic", device.icon)),
                            device.name.clone(),
                            None,
                            pairing.then_some(T.connecting),
                            self.bt_pairing.is_none().then(|| Message::BtPair(device.path.clone())),
                        ));
                    }
                    if let Some(err) = &self.bt_error {
                        column = column.push(container(error_text(err)).padding([4, INSET]));
                    }
                }
                footer = Some((T.bluetooth_settings, &["bluetooth"]));
            }
            Page::Vpn => {
                column = column.push(self.page_header(T.vpn, None));
                for vpn in &self.net.vpns {
                    let (subtitle, message) = match &vpn.active {
                        Some((path, up)) => (
                            Some(if *up { T.connected } else { T.connecting }.to_string()),
                            Message::Disconnect(path.clone()),
                        ),
                        None => (None, Message::Connect(vpn.path.clone())),
                    };
                    column = column.push(self.item(
                        named("network-vpn-symbolic"),
                        vpn.name.clone(),
                        subtitle,
                        vpn.active.is_some(),
                        Some(message),
                    ));
                }
                footer = Some((T.vpn_settings, &["vpn"]));
            }
            Page::Power => {
                column = column.push(self.page_header(T.power, None));
                for profile in &self.profiles.available {
                    column = column.push(self.item(
                        icons::power_profile(profile),
                        profile_name(profile),
                        Some(profile_hint(profile).to_string()),
                        *profile == self.profiles.active,
                        Some(Message::Profile(profile.clone())),
                    ));
                }
                if let Some(h) = self.battery_health.as_ref().filter(|_| self.battery.is_some()) {
                    column = column.push(battery_health(h));
                }
                if let Some((_, on, _)) = &self.charge_limit {
                    column = column.push(
                        widget::Column::new()
                            .padding([8, INSET])
                            .spacing(2)
                            .push(switch(T.charge_limit, *on, Message::SetChargeLimit))
                            .push(text::caption(T.charge_limit_hint)),
                    );
                }
                if self.battery.is_some() {
                    column = column.push(container(switch(T.charge_alert, self.prefs.charge_alert, Message::ChargeAlert)).padding([8, INSET]));
                }
                footer = Some((T.power_settings, &["power"]));
            }
            Page::Confirm(id) => {
                let name = self.tile_name(Tile::Custom(id));
                column = column
                    .push(self.page_header(&name, None))
                    .push(container(text::body(T.confirm_run)).padding([8, INSET]))
                    .push(
                        widget::Row::new()
                            .spacing(8)
                            .padding([8, INSET])
                            .push(widget::space().width(Length::Fill))
                            .push(button::standard(T.cancel).on_press(Message::Page(Page::Main)))
                            .push(button::destructive(T.run).on_press(Message::RunCustom(id))),
                    );
            }
            Page::Displays => {
                column = column.push(self.page_header(T.displays, None));
                let enabled = self.displays.iter().filter(|d| d.enabled).count();
                for d in &self.displays {
                    let name = d.name.clone();
                    // The last one on stays on.
                    let can_switch = !d.enabled || enabled > 1;
                    let mut block = widget::Column::new().spacing(6).padding([8, INSET]).push(
                        widget::Row::new()
                            .spacing(8)
                            .align_y(Alignment::Center)
                            .push(icon::from_name(if d.builtin() { "laptop-symbolic" } else { "video-display-symbolic" }).size(20))
                            .push(
                                widget::Column::new()
                                    .push(text::body(if d.model.is_empty() { d.name.clone() } else { d.model.clone() }))
                                    .push(text::caption(d.name.clone()))
                                    .width(Length::Fill),
                            )
                            .push(widget::toggler(d.enabled).on_toggle_maybe(can_switch.then(|| {
                                let name = name.clone();
                                move |on| Message::DisplayOn(name.clone(), on)
                            }))),
                    );
                    // Mirroring another: that, and a way back to a display of its own.
                    if let Some(from) = d.mirroring.as_ref().filter(|_| d.enabled) {
                        block = block.push(
                            widget::Row::new()
                                .spacing(8)
                                .align_y(Alignment::Center)
                                .push(text::caption(format!("{} → {from}", T.mirror)).width(Length::Fill))
                                .push(button::text(T.stop_mirroring).class(style::card_button()).on_press(Message::DisplayOn(name.clone(), true))),
                        );
                    } else if d.enabled {
                        let scales = [1.0f32, 1.25, 1.5, 2.0].into_iter().fold(widget::Row::new().spacing(2), |row, s| {
                            row.push(choice(format!("{:.0}%", s * 100.0), (d.scale - s).abs() < 0.01, Message::DisplayScale(name.clone(), s)))
                        });
                        block = block.push(text::caption(T.scale)).push(scales);
                        let others: Vec<&displays::Display> = self.displays.iter().filter(|o| o.enabled && o.name != d.name).collect();
                        if !others.is_empty() {
                            let mirror = others.into_iter().fold(widget::Row::new().spacing(2), |row, o| {
                                row.push(button::text(o.name.clone()).class(style::card_button()).on_press(Message::Mirror(name.clone(), o.name.clone())))
                            });
                            block = block.push(text::caption(T.mirror)).push(mirror);
                        }
                    }
                    column = column.push(block);
                }
                footer = Some((T.display_settings, &["displays"]));
            }
            Page::Drives => {
                column = column.push(self.page_header(T.drives, None));
                if let Some(err) = &self.eject_error {
                    column = column.push(container(error_text(err)).padding([4, INSET]));
                }
                for drive in &self.drives {
                    column = column.push(
                        widget::Row::new()
                            .spacing(8)
                            .padding([4, INSET])
                            .align_y(Alignment::Center)
                            .push(icon::from_name("drive-removable-media-symbolic").size(20))
                            .push(
                                button::custom(
                                    widget::Column::new()
                                        .push(text::body(drive.name.clone()))
                                        .push(text::caption(format!("{} · {}", drive.size, drive.mount))),
                                )
                                .class(style::flat())
                                .width(Length::Fill)
                                .on_press(Message::OpenPath(drive.mount.clone())),
                            )
                            .push(widget::tooltip(
                                button::icon(icon::from_name("media-eject-symbolic"))
                                    .class(style::card_button())
                                    .padding(6)
                                    .on_press_maybe((!self.ejecting).then(|| Message::Eject(drive.clone()))),
                                text::caption(T.eject),
                                widget::tooltip::Position::Left,
                            )),
                    );
                }
            }
            Page::Network => {
                let name = self.details.as_ref().map_or(String::new(), |d| d.name.clone());
                column = column.push(self.page_header(&name, None));
                if let Some(d) = &self.details {
                    let rows = [("IPv4", d.ipv4.clone()), ("IPv6", d.ipv6.clone()), (T.gateway, d.gateway.clone())]
                        .into_iter()
                        .chain(std::iter::once(("DNS", (!d.dns.is_empty()).then(|| d.dns.join(", ")))));
                    for (label, value) in rows {
                        let Some(value) = value else { continue };
                        column = column.push(
                            widget::Row::new()
                                .spacing(8)
                                .padding([4, INSET])
                                .align_y(Alignment::Center)
                                .push(widget::Column::new().push(text::caption(label)).push(text::body(value.clone())).width(Length::Fill))
                                .push(widget::tooltip(
                                    button::icon(icon::from_name(flourish::copy_icon(self.copied.as_ref(), &value)))
                                        .class(style::card_button())
                                        .padding(6)
                                        .on_press(Message::Copy(value)),
                                    text::caption(T.copy),
                                    widget::tooltip::Position::Left,
                                )),
                        );
                    }
                }
                // The Wi-Fi in use, to join from a phone.
                // Only when asked for: it holds the password, for anyone to
                // read off the screen.
                if let Some(ap) = self.net.access_points.iter().find(|ap| ap.active) {
                    // Greyed out where the password can't be had.
                    let sharable = !ap.secure || (ap.saved.is_some() && self.wifi_unshared.as_ref() != Some(&ap.ssid));
                    column = column.push(
                        container(
                            button::standard(T.share_wifi)
                                .leading_icon(crate::icons::qr_code())
                                .on_press_maybe(sharable.then_some(Message::ShowQr(!self.show_qr))),
                        )
                        .padding([8, INSET]),
                    );
                    if let Some((_, qr)) = self.wifi_qr.clone().filter(|(ssid, _)| self.show_qr && *ssid == ap.ssid) {
                        column = column.push(qr_view(qr));
                    }
                }
                footer = Some((T.network_settings, if self.net.primary.as_ref().is_some_and(|p| p.wired) { &["wired"] } else { &["wireless"] }));
            }
            Page::Dns => {
                column = column.push(self.page_header("DNS", None));
                for choice in sys::Dns::ALL {
                    let servers = choice.servers().iter().map(|s| std::net::Ipv4Addr::from(*s).to_string()).collect::<Vec<_>>().join(", ");
                    column = column.push(self.item(
                        named("network-server-symbolic"),
                        choice.name().unwrap_or(T.automatic),
                        Some(if servers.is_empty() { T.dns_automatic_hint.to_string() } else { servers }),
                        self.dns == Some(choice),
                        Some(Message::SetDns(choice)),
                    ));
                }
                column = column.push(container(text::caption(T.dns_hint)).padding([8, INSET]));
                footer = Some((T.network_settings, &["wired"]));
            }
            Page::Sound => {
                column = column.push(self.page_header(T.sound_output, None));
                for output in &self.audio.outputs {
                    column = column.push(self.item(
                        named("audio-speakers-symbolic"),
                        output.description.clone(),
                        None,
                        output.default,
                        Some(Message::Output(output.name.clone())),
                    ));
                }
                if !self.audio.inputs.is_empty() {
                    column = column.push(container(text::heading(T.mic)).padding([12, INSET, 4, INSET]));
                    for input in &self.audio.inputs {
                        column = column.push(self.item(
                            named("audio-input-microphone-symbolic"),
                            input.description.clone(),
                            None,
                            input.default,
                            Some(Message::Input(input.name.clone())),
                        ));
                    }
                }
                column = column.push(container(self.mixer()).padding([0, 14]));
                footer = Some((T.sound_settings, &["sound"]));
            }
            Page::Pomodoro => {
                column = column.push(self.page_header(T.pomodoro, None));
                let left = pomodoro::clock(self.pomodoro.remaining(Instant::now()));
                column = column.push(
                    widget::Column::new()
                        .spacing(8)
                        .padding([8, INSET])
                        .align_x(Alignment::Center)
                        .width(Length::Fill)
                        .push(text::title1(left))
                        .push(text::body(self.phase_name()))
                        .push(self.pomodoro_controls())
                        .push(
                            [(25, 5, 15), (50, 10, 20), (15, 3, 10)]
                                .into_iter()
                                .fold(widget::Row::new().spacing(4).align_y(Alignment::Center), |row, (f, b, lb)| {
                                    row.push(choice(
                                        format!("{f} / {b}"),
                                        self.prefs.pomodoro_focus == f && self.prefs.pomodoro_break == b,
                                        Message::PomodoroPreset(f, b, lb),
                                    ))
                                }),
                        ),
                );
                column = column.push(
                    widget::Row::new()
                        .padding([8, INSET])
                        .align_y(Alignment::Center)
                        .push(text::body(T.show_on_panel).width(Length::Fill))
                        .push(widget::toggler(self.prefs.pomodoro_panel).on_toggle(Message::PomodoroPanel)),
                );
                column = column.push(container(switch(T.focus_dnd, self.prefs.focus_dnd, Message::FocusDnd)).padding([8, INSET]));
                let eye_label = match self.eye_care.remaining(Instant::now()) {
                    Some(rem) if self.prefs.eye_care => format!("{} ({})", T.eye_care, pomodoro::clock(rem)),
                    _ => T.eye_care.to_string(),
                };
                column = column.push(
                    widget::Row::new()
                        .padding([8, INSET])
                        .align_y(Alignment::Center)
                        .push(
                            widget::Column::new()
                                .push(text::body(eye_label))
                                .push(text::caption(T.eye_care_hint))
                                .width(Length::Fill),
                        )
                        .push(widget::toggler(self.prefs.eye_care).on_toggle(Message::EyeCareToggle)),
                );
                column = column.push(focus_week(&self.focus_days, self.now.date()));
            }
            Page::KeepAwake => {
                column = column.push(self.page_header(T.keep_awake, None));
                let on = self.inhibit.is_some();
                for (minutes, label) in [(30, "30 min"), (60, "1 h"), (120, "2 h"), (240, "4 h")] {
                    let picked = on && self.awake_until.as_ref().is_some_and(|(_, m)| *m == minutes);
                    column = column.push(self.item(icons::keep_awake(), label, None, picked, Some(Message::KeepAwake(Some(minutes)))));
                }
                column = column.push(self.item(
                    icons::keep_awake(),
                    T.until_off,
                    None,
                    on && self.awake_until.is_none(),
                    Some(Message::KeepAwake(Some(0))),
                ));
                // Also while it's being asked for: to call that off.
                if on || self.inhibiting {
                    column = column.push(self.item(icons::keep_awake(), T.off, None, false, Some(Message::KeepAwake(None))));
                }
            }
            Page::Hotspot => {
                let hotspot = self.net.hotspot.as_ref();
                let on = hotspot.is_some_and(|h| h.active.is_some());
                column = column.push(self.page_header(T.hotspot, Some((on, Message::SetHotspot))));
                if let Some(h) = hotspot {
                    let line = |label: &'static str, value: String| {
                        widget::Row::new()
                            .spacing(12)
                            .padding([8, INSET])
                            .push(text::body(label).width(Length::Fill))
                            .push(text::body(value).font(cosmic::font::bold()))
                    };
                    column = column.push(line(T.network_name, h.ssid.clone()));
                    if let Some(password) = &self.hotspot_password {
                        column = column.push(line(T.password, password.clone()));
                        if let Some(qr) = self.hotspot_qr.clone() {
                            column = column.push(qr_view(qr));
                        }
                    }
                } else {
                    column = column.push(container(text::caption(T.hotspot_hint)).padding([8, INSET]));
                }
                footer = Some((T.network_settings, &["wireless"]));
            }
            Page::Keyboard => {
                column = column.push(self.page_header(T.keyboard, None));
                for (i, layout) in self.layouts.iter().enumerate() {
                    column = column.push(self.item(
                        named("input-keyboard-symbolic"),
                        layout.name.clone(),
                        Some(if layout.variant.is_empty() { layout.code.clone() } else { format!("{} · {}", layout.code, layout.variant) }),
                        i == self.layout,
                        Some(Message::KeyboardLayout(i)),
                    ));
                }
                footer = Some((T.keyboard_settings, &["keyboard"]));
            }
            Page::Tiling => {
                // As COSMIC's tiling applet has it, with what COSMIC Settings
                // keeps under Window management: the active workspace in the
                // header, then each, then new ones, then how windows look and
                // follow the pointer.
                let on = self.tiling.unwrap_or(false);
                column = column.push(self.page_header(T.tiling, Some((on, |on| Message::Windowing(Windowing::Current(on))))));
                if self.spaces.len() > 1 {
                    column = column.push(container(text::heading(T.workspaces)).padding([8, INSET, 4, INSET]));
                    // Each a button, lit while it tiles; the one in use in bold.
                    let mut row = widget::Row::new().spacing(6);
                    for space in &self.spaces {
                        let label = text::body(space.name.clone()).font(if space.active { cosmic::font::bold() } else { cosmic::font::default() });
                        row = row.push(
                            button::custom(container(label).center_x(Length::Fixed(28.0)))
                                .class(if space.tiling { style::picked() } else { style::card_button() })
                                .padding([6, 4])
                                .on_press(Message::Windowing(Windowing::Space(space.id, !space.tiling))),
                        );
                    }
                    column = column.push(container(row.wrap().vertical_spacing(6)).padding([0, INSET, 4, INSET]));
                }
                let w = self.windowing;
                column = column.push(container(widget::divider::horizontal::default()).padding([4, 14]));
                column = column.push(container(text::heading(T.new_workspace)).padding([8, INSET, 4, INSET]));
                column = column.push(self.item(named("view-grid-symbolic"), T.tiled, None, w.new_tiled, Some(Message::Windowing(Windowing::New(true)))));
                column = column.push(self.item(named("window-restore-symbolic"), T.floating, None, !w.new_tiled, Some(Message::Windowing(Windowing::New(false)))));
                column = column.push(container(widget::divider::horizontal::default()).padding([4, 14]));
                let number = |label: &'static str, value: u32, min: u32, max: u32, set: fn(u32) -> Windowing| {
                    widget::Row::new()
                        .padding([4, INSET])
                        .align_y(Alignment::Center)
                        .push(text::body(label).width(Length::Fill))
                        .push(widget::spin_button(value.to_string(), value, 1, min, max, move |v| Message::Windowing(set(v))))
                };
                column = column.push(container(switch(T.active_hint, w.hint, |on| Message::Windowing(Windowing::Hint(on)))).padding([8, INSET]));
                if w.hint {
                    column = column.push(number(T.hint_size, w.hint_size, 0, 64, Windowing::HintSize));
                }
                column = column.push(number(T.gaps, w.gap, w.hint_size, 500, Windowing::Gap));
                column = column.push(container(switch(T.focus_follows_cursor, w.focus_follows_cursor, |on| Message::Windowing(Windowing::FocusFollowsCursor(on)))).padding([8, INSET]));
                column = column.push(container(switch(T.cursor_follows_focus, w.cursor_follows_focus, |on| Message::Windowing(Windowing::CursorFollowsFocus(on)))).padding([8, INSET]));
                footer = Some((T.window_management_settings, &["window-management"]));
            }
            Page::Password => column = column.push(container(self.password_page()).padding([0, 14])),
            Page::Main => {}
        }
        let footer = footer.map(|(label, page)| self.more(label, page));
        let bottom = if footer.is_some() { 0.0 } else { 14.0 };
        let page = widget::Column::new().push(container(column).padding([14.0, 0.0, bottom, 0.0])).push_maybe(footer);
        container(page).padding(iced::Padding { left: slide, ..Default::default() }).into()
    }

    pub(super) fn password_page(&self) -> Element<'_, Message> {
        let Some((request, value)) = &self.password else {
            return text::body("").into();
        };
        widget::Column::new()
            .spacing(12)
            .push(text::title4(format!("{} {}", T.password_for, request.connection)))
            .push(
                widget::secure_input(T.password, value.as_str(), None, true)
                    .on_input(Message::PasswordInput)
                    .on_submit(|_| Message::PasswordSubmit),
            )
            .push(
                widget::Row::new()
                    .align_y(Alignment::Center)
                    .push(text::body(T.remember).width(Length::Fill))
                    .push(widget::toggler(self.remember).on_toggle(Message::Remember)),
            )
            .push(
                widget::Row::new()
                    .spacing(8)
                    .push(widget::space().width(Length::Fill))
                    .push(button::standard(T.cancel).on_press(Message::PasswordCancel))
                    .push(button::suggested(T.connect).on_press(Message::PasswordSubmit)),
            )
            .into()
    }
}

/// The battery's wear, what flows in or out now, and its charge today.
fn battery_health(h: &sys::BatteryHealth) -> Element<'static, Message> {
    let fact = |label: &'static str, value: String| widget::Row::new().push(text::body(label).width(Length::Fill)).push(text::caption(value));
    let mut column = widget::Column::new().padding([8, INSET]).spacing(4);
    if let Some(health) = h.health {
        column = column.push(fact(T.battery_health, format!("{:.0}%", health * 100.0)));
    }
    if let Some(cycles) = h.cycles {
        column = column.push(fact(T.charge_cycles, cycles.to_string()));
    }
    if h.rate > 0.0 {
        let label = if h.charging { T.charging_rate } else { T.discharging_rate };
        column = column.push(fact(label, format!("{:.1} W", h.rate)));
    }
    if h.history.len() > 1 {
        column = column.push(text::caption(T.charge_history)).push(
            iced::widget::canvas(sky::Kept(sky::Curve { values: h.history.clone(), grow: 1.0 }))
                .width(Length::Fill)
                .height(Length::Fixed(40.0)),
        );
    }
    column.into()
}

/// The week's focus: a bar a day, today's in the accent, and the totals.
fn focus_week(days: &pomodoro::Days, today: civil::Date) -> Element<'static, Message> {
    const HIGH: f32 = 48.0;
    let week = pomodoro::week(days, today);
    // An hour fills at least half: a short day isn't a full bar.
    let most = week.iter().map(|&(_, m)| m).max().unwrap_or(0).max(120) as f32;
    let total: u32 = week.iter().map(|&(_, m)| m).sum();
    let done_today = week.iter().find(|&&(d, _)| d == today).map_or(0, |&(_, m)| m);
    let streak = pomodoro::streak(days, today);
    let mut bars = widget::Row::new().spacing(6).height(Length::Fixed(HIGH)).align_y(Alignment::End);
    let mut labels = widget::Row::new().spacing(6);
    for &(day, minutes) in &week {
        let lit = day == today;
        bars = bars.push(
            container(widget::space())
                .width(Length::Fill)
                .height(Length::Fixed((HIGH * minutes as f32 / most).max(2.0)))
                .class(theme::Container::custom(move |theme| {
                    let color = if lit { Color::from(theme.cosmic().accent_color()) } else { Color { a: 0.3, ..Color::from(theme.cosmic().on_bg_color()) } };
                    container::Style { background: Some(color.into()), border: iced::Border { radius: 2.0.into(), ..Default::default() }, ..Default::default() }
                })),
        );
        labels = labels.push(container(text::caption(i18n::weekday_short(day))).center_x(Length::Fill));
    }
    widget::Column::new()
        .padding([8, INSET])
        .spacing(4)
        .push(
            widget::Row::new()
                .align_y(Alignment::Center)
                .push(text::heading(T.this_week).width(Length::Fill))
                .push(text::caption(pomodoro::hours_minutes(total))),
        )
        .push(bars)
        .push(labels)
        .push(
            widget::Row::new()
                .spacing(6)
                .align_y(Alignment::Center)
                .push(text::caption(format!("{} · {}", T.today, pomodoro::hours_minutes(done_today))).width(Length::Fill))
                // The number apart from its label: the translations take no numbers.
                .push_maybe((streak > 0).then(|| text::caption(T.days_in_a_row)))
                .push_maybe((streak > 0).then(|| text::caption(format!("🔥 {streak}")).font(cosmic::font::bold()))),
        )
        .into()
}

/// A network's name, with a lock when it asks for a password.
fn wifi_name(ap: &sys::AccessPoint) -> String {
    if ap.secure { format!("{} 🔒", ap.ssid) } else { ap.ssid.clone() }
}

/// How far a page's content sits in from the popup's sides.
const INSET: u16 = 24;

/// An item's icon, name, line under it and tick.
fn item_body(icon_handle: icon::Handle, title: String, subtitle: Option<String>, checked: bool) -> Element<'static, Message> {
    let mut label = widget::Column::new().push(text::body(title));
    if let Some(subtitle) = subtitle {
        label = label.push(text::caption(subtitle));
    }
    let mut row = widget::Row::new()
        .spacing(12)
        .align_y(Alignment::Center)
        .push(icon::icon(icon_handle).size(20))
        .push(widget::container(label).width(Length::Fill));
    if checked {
        // The tick in the accent, as COSMIC marks what's picked.
        let accent = |theme: &cosmic::Theme| iced::widget::svg::Style { color: Some(theme.cosmic().accent_color().into()) };
        row = row.push(icon::from_name("object-select-symbolic").size(16).icon().class(theme::Svg::Custom(std::rc::Rc::new(accent))));
    }
    row.into()
}

/// A row that runs edge to edge, square, highlighted the way COSMIC's
/// applets highlight theirs, its content `inset` from the sides.
pub(super) fn menu_row(row: impl Into<Element<'static, Message>>, inset: u16, message: Option<Message>) -> Element<'static, Message> {
    button::custom(row).class(theme::Button::AppletMenu).padding([8, inset]).width(Length::Fill).on_press_maybe(message).into()
}

/// A device or network: its icon, name and a line under it, with how it
/// stands ("Connected") at the right, as COSMIC's applets show them.
fn status_row(
    icon_handle: icon::Handle,
    title: String,
    subtitle: Option<String>,
    status: Option<&'static str>,
    message: Option<Message>,
) -> Element<'static, Message> {
    let mut label = widget::Column::new().push(text::body(title));
    if let Some(subtitle) = subtitle {
        label = label.push(text::caption(subtitle));
    }
    let mut row = widget::Row::new()
        .spacing(12)
        .align_y(Alignment::Center)
        .push(icon::icon(icon_handle).size(20))
        .push(container(label).width(Length::Fill));
    if let Some(status) = status {
        row = row.push(text::body(status));
    }
    menu_row(row, INSET, message)
}
