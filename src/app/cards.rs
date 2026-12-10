// SPDX-License-Identifier: GPL-3.0-only

//! The popup's cards: calendar, weather, notifications, the dynamic
//! island, and the cards turned on in the editor.

use super::*;
use crate::config::Scenery;

impl App {
    pub(super) fn month_grid(&self) -> Element<'_, Message> {
        let first = self.visible;
        let today = self.now.date();
        let lead = i18n::week_offset(first);
        let start = first.saturating_sub(jiff::Span::new().days(lead));
        let title = i18n::month_title(first);
        let mut grid = widget::Column::new().spacing(2).push(
            widget::Row::new()
                .align_y(Alignment::Center)
                .push(button::icon(icon::from_name("go-previous-symbolic")).class(style::card_button()).on_press(Message::PrevMonth))
                .push(widget::container(text::heading(title)).center_x(Length::Fill))
                .push(button::icon(icon::from_name("go-next-symbolic")).class(style::card_button()).on_press(Message::NextMonth)),
        );
        // Before each row, so set, its week of the year.
        let numbered = self.prefs.calendar_week_column;
        let week_of = |text: String, lit: bool| {
            numbered.then(|| {
                widget::container(text::caption(text).class(if lit {
                    theme::Text::Accent
                } else {
                    theme::Text::Custom(|theme| iced::widget::text::Style {
                        color: Some(Color::from(theme.cosmic().on_bg_color()).scale_alpha(0.45)),
                        ..Default::default()
                    })
                }))
                .center_x(Length::Fixed(20.0))
            })
        };
        let height = Length::Fixed(if self.prefs.dense { 32.0 } else { 38.0 });
        let mut names = widget::Row::new().spacing(2).push_maybe(week_of(String::new(), false));
        for head in i18n::weekday_heads() {
            names = names.push(widget::container(text::caption(head)).center_x(Length::Fill));
        }
        grid = grid.push(names);
        // Precompute moon marks for the 42 visible cells once per (month, timezone).
        let moons = {
            use std::sync::{LazyLock, Mutex};
            type Cache = Option<(jiff::civil::Date, String, [Option<bool>; 42])>;
            static MOONS: LazyLock<Mutex<Cache>> = LazyLock::new(|| Mutex::new(None));
            let tz = self.now.time_zone();
            let tz_key = tz.iana_name().unwrap_or_default();
            let mut guard = MOONS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((cached_start, cached_tz, marks)) = guard.as_ref()
                && *cached_start == start
                && cached_tz == tz_key
            {
                *marks
            } else {
                let mut marks = [None; 42];
                for (idx, slot) in marks.iter_mut().enumerate() {
                    let d = start.saturating_add(jiff::Span::new().days(idx as i64));
                    *slot = crate::moon::mark(d, tz);
                }
                *guard = Some((start, tz_key.to_string(), marks));
                marks
            }
        };
        // Six weeks whatever the month takes (four to six): the card stays
        // as tall from one month to the next.
        for week in 0..6 {
            let monday = start.saturating_add(jiff::Span::new().days(week * 7));
            let week_num = i18n::week_number(monday);
            // A button: the whole week's events under the month, its number
            // lit while they show.
            let week_btn = week_of(week_num.to_string(), self.week_shown == Some(monday)).map(|number| {
                button::custom(number.center_y(Length::Fill)).class(style::flat()).padding(0).height(height).on_press(Message::Week(monday))
            });
            let mut row = widget::Row::new().spacing(2).align_y(Alignment::Center).push_maybe(week_btn);
            for i in 0..7 {
                let day = monday.saturating_add(jiff::Span::new().days(i));
                // The months before and after fill the rows, faint.
                let other = day.month() != first.month();
                let selected = day == self.selected;
                let busy = self.events.as_ref().is_some_and(|e| e.contains_key(&day));
                let birthday = self.events.as_ref().and_then(|e| e.get(&day)).is_some_and(|e| e.iter().any(|e| e.birthday));
                let weekend = self.prefs.calendar_weekends && day.weekday().to_monday_zero_offset() >= 5;
                let holiday = self.prefs.calendar_holidays
                    && self.events.as_ref().and_then(|e| e.get(&day)).is_some_and(|e| e.iter().any(|e| e.holiday));
                let mut number = text::body(day.day().to_string());
                if day == today && !selected {
                    number = number.class(theme::Text::Accent).font(cosmic::font::bold());
                } else if (weekend || holiday) && !selected {
                    // Saturdays, Sundays and holidays in red, as wall
                    // calendars print them.
                    number = number.class(if other {
                        theme::Text::Custom(|theme| iced::widget::text::Style {
                            color: Some(Color::from(theme.cosmic().destructive_color()).scale_alpha(0.4)),
                            ..Default::default()
                        })
                    } else {
                        theme::Text::Custom(|theme| iced::widget::text::Style { color: Some(theme.cosmic().destructive_color().into()), ..Default::default() })
                    });
                } else if other && !selected {
                    number = number.class(theme::Text::Custom(|theme| iced::widget::text::Style {
                        color: Some(Color::from(theme.cosmic().background(false).on).scale_alpha(0.4)),
                        ..Default::default()
                    }));
                }
                let dot: Element<'_, Message> = match () {
                    _ if birthday => self.cake(day, selected, 11.0, 8.0),
                    _ if busy => dot(selected),
                    _ => widget::space().height(5).into(),
                };
                let cell = widget::Column::new()
                    .spacing(2)
                    .align_x(Alignment::Center)
                    .push(number)
                    .push(dot);
                let cell = widget::container(cell).center_x(Length::Fill);
                // Full and new moons, faint in the corner.
                let cell: Element<'_, Message> = match moons[(week * 7 + i) as usize] {
                    Some(full) => iced::widget::Stack::new()
                        .push(cell)
                        .push(widget::container(moon_mark(full, selected)).align_right(Length::Fill).padding([0, 5]))
                        .into(),
                    None => cell.into(),
                };
                row = row.push(
                    button::custom(cell)
                        .class(if selected { style::picked() } else { style::flat() })
                        .padding([if self.prefs.dense { 1 } else { 4 }, 0])
                        .width(Length::Fill)
                        .height(height)
                        .on_press(Message::Day(day)),
                );
            }
            grid = grid.push(row);
        }
        grid.into()
    }

    pub(super) fn calendar_view(&self) -> Element<'_, Message> {
        // Closed: today, and what's next today.
        let today = self.now.date();
        let next = self.today.as_ref().and_then(|events| {
            let now = self.now.time();
            events.iter().find(|e| e.end.or(e.start).is_none_or(|t| t >= now))
        });
        let counting = self.countdown();
        // Closed, the countdown stands here; open, on a line of its own.
        let summary = match (next, &self.events, counting.as_ref().filter(|_| !self.prefs.calendar_open)) {
            (Some(e), ..) => match e.start {
                Some(start) => format!("{} {}", i18n::clock(start), e.summary),
                None => e.summary.clone(),
            },
            (None, Some(_), Some(counting)) => counting.clone(),
            // Today had events, all over by now.
            (None, Some(_), None) if self.today.as_ref().is_some_and(|e| !e.is_empty()) => T.no_more_events.to_string(),
            (None, Some(_), None) => T.no_events.to_string(),
            (None, None, _) => T.no_calendar.to_string(),
        };
        let shown = self.openness("calendar", self.prefs.calendar_open);
        let label = widget::Row::new()
            .spacing(12)
            .align_y(Alignment::Center)
            .push(icon::from_name("x-office-calendar-symbolic").size(24))
            .push(
                widget::Column::new()
                    .push(self.calendar_title(today))
                    .push(
                        widget::Row::new()
                            .spacing(6)
                            .push(container(text::caption(summary).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                            // "Week 49", so set, under the day of the year.
                            .push_maybe(self.prefs.calendar_week.then(|| {
                                text::caption(i18n::week(today)).class(theme::Text::Custom(|theme| iced::widget::text::Style {
                                    color: Some(Color::from(theme.cosmic().on_bg_color()).scale_alpha(0.6)),
                                    ..Default::default()
                                }))
                            })),
                    )
                    .width(Length::Fill),
            )
            .push(self.chevron(shown))
            .into();
        let head = self.collapsible_head(label, self.meeting().and_then(|m| self.join_button(m)), Message::ToggleCalendar);
        let whole = self.prefs.calendar_scenery == Scenery::Card;
        let head: Element<'_, Message> = if whole { head } else { self.snowing(head) };
        if shown <= 0.0 {
            return if whole { self.snowing(head) } else { head };
        }
        // A month turned to comes in from its side.
        let (forward, slide) = match self.month_turned {
            Some((forward, at)) if self.prefs.animate => (forward, (1.0 - sky::ease(at.elapsed().as_secs_f32(), 0.25)) * 40.0),
            _ => (true, 0.0),
        };
        let agenda = self.prefs.calendar_agenda;
        // "Trip to Rome · in 23 days", and a button to let it go.
        let counting = counting.map(|label| {
            widget::Row::new()
                .spacing(6)
                .align_y(Alignment::Center)
                .push(icon::from_name("starred-symbolic").size(12))
                .push(container(text::caption(label).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                .push(small_button("window-close-symbolic", T.unpin.to_string(), Message::Countdown(None)))
        });
        let mut column = widget::Column::new()
            .spacing(8)
            .push_maybe(counting)
            .push(widget::container(self.calendar_switch(agenda)).center_x(Length::Fill));
        if !agenda {
            let grid = container(self.month_grid()).padding(if forward { [0.0, 0.0, 0.0, slide] } else { [0.0, slide, 0.0, 0.0] });
            // The wheel over it turns the months.
            column = column.push(wheel(grid, Message::MonthWheel));
        }
        match &self.events {
            None => {
                column = column.push(
                    widget::Row::new()
                        .align_y(Alignment::Center)
                        .push(widget::space().width(Length::Fill))
                        .push(button::text(T.add_accounts).class(style::card_button()).on_press(Message::Spawn("gnome-online-accounts-gtk", &[]))),
                );
            }
            Some(_) if agenda => {
                // Shown once read: no "no events" before.
                if let Some(days) = &self.agenda {
                    let shown = calendar::agenda(days, today, self.prefs.agenda_days());
                    if shown.is_empty() {
                        column = column.push(text::caption(T.no_events_week));
                    }
                    for (day, events) in shown {
                        column = column.push(text::heading(Self::day_name(day, today)));
                        for event in events {
                            column = column.push(self.event_row(event, day));
                        }
                    }
                }
            }
            Some(days) => {
                // A week picked by its number, while the numbers show.
                let week = self.week_shown.filter(|_| self.prefs.calendar_week_column);
                // The picked day or week, and back to today from another.
                column = column.push(
                    widget::Row::new()
                        .align_y(Alignment::Center)
                        .push(text::heading(week.map_or_else(|| i18n::long_date(self.selected), i18n::week)).width(Length::Fill))
                        .push(button::text(T.today).class(style::card_button()).on_press_maybe(
                            (self.selected != today || self.visible != today.first_of_month() || week.is_some()).then_some(Message::Today),
                        )),
                );
                // The week's days that have events, each under its name, as
                // far as the month's events go: a neighbouring month's days
                // in its first and last rows aren't read.
                let shown = match week {
                    Some(start) => calendar::agenda(days, start, 7),
                    None => calendar::agenda(days, self.selected, 1),
                };
                if shown.is_empty() {
                    column = column.push(text::caption(T.no_events));
                }
                for (day, events) in shown {
                    if week.is_some() {
                        column = column.push(text::heading(Self::day_name(day, today)));
                    }
                    for event in events {
                        column = column.push(self.event_row(event, day));
                    }
                }
            }
        }
        if self.events.is_some() {
            // "14:30 Dentist": an hour then; without a time, all day.
            column = column.push(
                widget::text_input(T.add_event, self.event_input.as_str())
                    .on_input(Message::EventInput)
                    .on_submit(|_| Message::AddEvent),
            );
            if let Some(err) = &self.event_error {
                column = column.push(error_text(err));
            }
        }
        let card = widget::Column::new().push(head).push(fold(container(column).padding([0, 12, 12, 12]).into(), shown, 640.0)).into();
        // Open: the month's picture over the whole card, if so set.
        if whole { self.snowing(card) } else { card }
    }

    /// What's running that speaks up: the music, who records.
    pub(super) fn island(&self) -> Option<(Element<'_, Message>, Look)> {
        let mut column = widget::Column::new().spacing(8);
        let mut any = false;
        if let Some(media) = &self.media {
            any = true;
            let art: Element<'_, Message> = match &media.art {
                Some(handle) => widget::image(handle.clone()).width(44).height(44).into(),
                None => icon::from_name("audio-x-generic-symbolic").size(44).into(),
            };
            let play = if media.playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" };
            let control = |name: &'static str, method: &'static str| {
                button::icon(icon::from_name(name)).class(style::card_button()).padding(6).on_press(Message::MediaControl(method))
            };
            // Where it plays, with more than one output: a click lists them
            // under the row, to switch.
            let outputs = &self.audio.outputs;
            let switching = (outputs.len() > 1).then(|| self.openness("island-outputs", self.island_outputs));
            let output = switching.map(|_| {
                let kind = outputs.iter().find(|o| o.default).map_or("audio-speakers-symbolic", |o| o.icon());
                let button = button::icon(icon::from_name(kind)).class(style::card_button()).padding(6).on_press(Message::IslandOutputs);
                widget::tooltip(button, text::caption(T.sound_output), widget::tooltip::Position::Top)
            });
            let mut player = widget::Column::new().spacing(8).push(
                widget::Row::new()
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .push(art)
                    .push(
                        widget::container(
                            widget::Column::new()
                                .push(
                                    widget::Row::new()
                                        .spacing(6)
                                        .align_y(Alignment::Center)
                                        .push_maybe(self.beat().filter(|_| media.playing).map(equalizer))
                                        .push(text::body(media.title.as_str()).wrapping(iced::widget::text::Wrapping::None)),
                                )
                                .push(text::caption(media.artist.as_str()).wrapping(iced::widget::text::Wrapping::None)),
                        )
                        .width(Length::Fill)
                        .clip(true),
                    )
                    .push(control("media-skip-backward-symbolic", "Previous"))
                    .push(control(play, "PlayPause"))
                    .push(control("media-skip-forward-symbolic", "Next"))
                    .push_maybe(output),
            );
            if let Some(shown) = switching.filter(|shown| *shown > 0.0) {
                let list = outputs.iter().fold(widget::Column::new(), |list, o| {
                    list.push(self.item(named(o.icon()), o.description.clone(), None, o.default, Some(Message::Output(o.name.clone()))))
                });
                player = player.push(fold(list.into(), shown, outputs.len() as f32 * 44.0));
            }
            // Where in the track: dragged, it's sought on release.
            if let Some(length) = media.length {
                let at = self.seek_drag.unwrap_or(media.at().as_secs_f32());
                player = player.push(
                    widget::Row::new()
                        .spacing(8)
                        .align_y(Alignment::Center)
                        .push(text::caption(minutes_seconds(Duration::from_secs_f32(at))))
                        .push(
                            widget::slider(0.0..=length.as_secs_f32(), at, Message::SeekDrag)
                                .step(1.0_f32)
                                .on_release(Message::Seek),
                        )
                        .push(text::caption(minutes_seconds(length))),
                );
            }
            // Several players: a carousel, turned by the wheel or a dot.
            if media.players.len() > 1 {
                let at = media.players.iter().position(|b| *b == media.bus).unwrap_or(0);
                player = player.push(carousel_dots(media.players.len(), at, |i| Message::MediaPlayer(media.players[i].clone())));
                column = column.push(wheel(player, Message::MediaWheel));
            } else {
                column = column.push(player);
            }
        }
        if let Some(meeting) = self.meeting() {
            any = true;
            let when = meeting.start.map(i18n::clock).unwrap_or_default();
            column = column.push(
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(icon::from_name("x-office-calendar-symbolic").size(16))
                    .push(
                        container(text::body(format!("{when} {}", meeting.summary)).wrapping(iced::widget::text::Wrapping::None))
                            .width(Length::Fill)
                            .clip(true),
                    )
                    .push_maybe(self.join_button(meeting)),
            );
        }
        if self.pomodoro.started() {
            any = true;
            // Quantize `done` and gate `confetti` to its active window so sky::Kept stays cached.
            let done = (self.pomodoro.done(Instant::now()) * 200.0).round() / 200.0;
            let confetti = self
                .confetti
                .filter(|_| self.prefs.animate)
                .map(|at| at.elapsed().as_secs_f32())
                .filter(|t| *t < sky::CONFETTI);
            column = column.push(
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(
                        iced::widget::canvas(sky::Kept(sky::Ring {
                            done,
                            pulse: if self.pomodoro.running() { self.pulse().unwrap_or(0.0) } else { 0.0 },
                            confetti,
                        }))
                        .width(Length::Fixed(24.0))
                        .height(Length::Fixed(24.0)),
                    )
                    .push(
                        text::body(format!(
                            "{} · {}",
                            self.phase_name(),
                            pomodoro::clock(self.pomodoro.remaining(Instant::now()))
                        ))
                        .width(Length::Fill),
                    )
                    .push(self.pomodoro_controls()),
            );
        }
        // A dot in the colors phones use: green camera, yellow microphone.
        let privacy = [
            (&self.camera, "filming", Color::from_rgb(0.3, 0.85, 0.4)),
            (&self.audio.recording, "recording", Color::from_rgb(1.0, 0.8, 0.2)),
        ];
        for (apps, what, color) in privacy {
            if apps.is_empty() {
                continue;
            }
            any = true;
            column = column.push(
                widget::Row::new()
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .push(privacy_dot(color))
                    .push(text::caption(i18n::using(what, apps))),
            );
        }
        any.then(|| (column.into(), Look::Slim))
    }

    /// An event on `day`: when, what and where; a birthday's cake, a
    /// meeting's Join.
    fn event_row<'a>(&'a self, event: &'a Event, day: jiff::civil::Date) -> Element<'a, Message> {
        let when = match (event.start, event.end) {
            (Some(s), Some(e)) => format!("{} – {}", i18n::clock(s), i18n::clock(e)),
            (Some(s), None) => i18n::clock(s),
            _ => T.all_day.to_string(),
        };
        let mut info = widget::Column::new().push(text::body(event.summary.as_str()));
        if !event.location.is_empty() {
            info = info.push(text::caption(event.location.as_str()));
        }
        widget::Row::new()
            .spacing(10)
            .align_y(Alignment::Center)
            .push(container(text::caption(when).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fixed(108.0)).clip(true))
            .push(container(info).width(Length::Fill))
            .push_maybe(event.birthday.then(|| self.cake(day, false, 16.0, 16.0)))
            .push_maybe(self.join_button(event))
            // On a day to come: count the days down to it, or no more.
            .push_maybe((day > self.now.date()).then(|| {
                let to = calendar::Countdown::to(event, day);
                let pinned = self.prefs.countdown.as_ref() == Some(&to);
                small_button(
                    if pinned { "starred-symbolic" } else { "non-starred-symbolic" },
                    if pinned { T.unpin } else { T.countdown }.to_string(),
                    Message::Countdown((!pinned).then_some(to)),
                )
            }))
            .into()
    }

    /// A day's name over its events: "Today", "Tomorrow", "Fri 4 Dec".
    fn day_name(day: jiff::civil::Date, today: jiff::civil::Date) -> String {
        match (day - today).get_days() {
            0 => T.today.to_string(),
            1 => T.tomorrow.to_string(),
            _ => format!("{} {}", i18n::weekday_short(day), i18n::short_date(day)),
        }
    }

    /// "Trip to Rome · in 23 days": the event counted down to. None in a
    /// preview: its name is the user's own.
    fn countdown(&self) -> Option<String> {
        let to = self.prefs.countdown.as_ref().filter(|_| !private())?;
        let when = match to.days_left(self.now.date())? {
            0 => T.today.to_string(),
            1 => T.tomorrow.to_string(),
            days => i18n::in_days(days),
        };
        Some(format!("{} · {when}", to.name))
    }

    /// Month or agenda, side by side.
    fn calendar_switch(&self, agenda: bool) -> Element<'static, Message> {
        let segment = |on: bool, icon_name: &'static str, name: &'static str| {
            button::custom(
                widget::Row::new()
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .push(icon::from_name(icon_name).size(14))
                    .push(text::caption(name)),
            )
            .class(style::segment(on == agenda))
            .padding([3, 12])
            .on_press(Message::CalendarAgenda(on))
        };
        container(
            widget::Row::new()
                .spacing(2)
                .push(segment(false, "view-grid-symbolic", T.month_view))
                .push(segment(true, "view-list-symbolic", T.agenda)),
        )
        .padding(2)
        .class(style::segments())
        .into()
    }

    /// Today's date, as the calendar's title: with a small star at
    /// Christmas, and (so set) the day of the year over its bar.
    fn calendar_title(&self, today: jiff::civil::Date) -> Element<'static, Message> {
        let christmas = today.month() == 12 && (24..=26).contains(&today.day());
        // The day of the year: "335/365" (numbers only, in any language),
        // counting up as the popup opens, over a thin bar of the year gone.
        let grow = self.intro();
        let (day, days) = (today.day_of_year() as f32, today.days_in_year() as f32);
        let shown = (day * grow).round().max(1.0) as u32;
        let width = 44.0;
        let bar = |fill: f32, lit: bool| {
            container(widget::space()).width(Length::Fixed(fill)).height(Length::Fixed(3.0)).class(theme::Container::custom(move |theme| {
                let cosmic = theme.cosmic();
                let color = if lit { Color::from(cosmic.accent_color()) } else { Color::from(cosmic.on_bg_color()).scale_alpha(0.15) };
                container::Style { background: Some(color.into()), border: iced::Border { radius: 1.5.into(), ..Default::default() }, ..Default::default() }
            }))
        };
        let gone = width * calendar::year_done(today) * grow;
        let year = widget::Column::new()
            .spacing(3)
            .align_x(Alignment::End)
            .push(text::caption(format!("{shown}/{days}", days = days as u32)).class(theme::Text::Custom(|theme| iced::widget::text::Style {
                color: Some(Color::from(theme.cosmic().on_bg_color()).scale_alpha(0.6)),
                ..Default::default()
            })))
            .push(widget::Row::new().push(bar(gone, true)).push(bar(width - gone, false)));
        widget::Row::new()
            .spacing(6)
            .align_y(Alignment::Center)
            .push(text::title4(i18n::long_date(today)))
            .push_maybe(christmas.then(|| iced::widget::canvas(sky::Kept(sky::Star)).width(Length::Fixed(10.0)).height(Length::Fixed(10.0))))
            .push(widget::space().width(Length::Fill))
            .push_maybe(self.prefs.calendar_year_day.then_some(year))
            .into()
    }

    /// The month's picture behind the calendar (its head, or all of it
    /// open) while the cards move, fading away as they stop.
    /// South of the equator (the weather's place says) the other way round.
    fn snowing<'a>(&self, head: Element<'a, Message>) -> Element<'a, Message> {
        let Some(t) = self.moving().filter(|_| self.prefs.calendar_scenery != Scenery::Off) else { return head };
        let fade = ((MOTION.as_secs_f32() - t) / 2.0).min(1.0);
        if fade <= 0.0 {
            return head;
        }
        let south = self.prefs.weather_place.as_ref().is_some_and(|p| p.latitude < 0.0);
        // ORBIT_MONTH=1..12 shows another month's (to look at them all).
        static OVERRIDE_MONTH: std::sync::LazyLock<Option<i8>> =
            std::sync::LazyLock::new(|| std::env::var("ORBIT_MONTH").ok().and_then(|m| m.parse().ok()));
        let month = OVERRIDE_MONTH.unwrap_or(self.now.month());
        let season = sky::Season::of(month, south);
        container(
            iced::widget::Stack::new()
                .push(head)
                .push_under(iced::widget::canvas(sky::Kept(sky::Seasonal { season, t, fade })).width(Length::Fill).height(Length::Fill)),
        )
        .clip(true)
        .into()
    }

    /// Seconds the cards have moved for since the popup opened, up to when
    /// they stop (see `MOTION`); none when they don't move.
    pub(super) fn moving(&self) -> Option<f32> {
        (self.prefs.animate && !self.prefs.calm).then(|| self.opened.elapsed().min(MOTION).as_secs_f32())
    }

    /// The equalizer's and the weather's time: unlike the rest's ambient
    /// motion it keeps going past MOTION (the music while it plays, the
    /// weather while the popup's open), so neither stops mid-move.
    pub(super) fn beat(&self) -> Option<f32> {
        (self.prefs.animate && !self.prefs.calm).then(|| self.opened.elapsed().as_secs_f32())
    }

    /// How far the forecast's bars have grown in since it came into view, 0 to 1.
    fn grown(&self) -> f32 {
        if !self.prefs.animate {
            return 1.0;
        }
        sky::ease(self.opened.max(self.weather_shown).elapsed().as_secs_f32(), 0.8)
    }

    /// How far the cards' bars have grown in since the popup opened, 0 to 1.
    pub(super) fn intro(&self) -> f32 {
        if self.prefs.animate { sky::ease(self.opened.elapsed().as_secs_f32(), 0.8) } else { 1.0 }
    }

    /// How open a card is, 0 to 1: on its way for a moment after it's
    /// opened or closed.
    fn openness(&self, key: &str, open: bool) -> f32 {
        let p = match self.toggled {
            Some((s, at)) if s == key && self.prefs.animate => sky::ease(at.elapsed().as_secs_f32(), 0.3),
            _ => 1.0,
        };
        if open { p } else { 1.0 - p }
    }

    /// How far what's under "More" is unfolded.
    pub(super) fn more_shown(&self) -> f32 {
        self.openness("more", self.prefs.more_open)
    }

    /// "More": a slim line naming the cards under it, a click unfolding them.
    pub(super) fn more_line(&self, tucked: &[Section], shown: f32) -> (Element<'_, Message>, Look) {
        let name = |section: Section| match section {
            Section::Script(id) => self.prefs.scripts.iter().find(|c| c.id == id).map_or(T.script_card, |c| c.name.as_str()),
            _ => section_name(section),
        };
        let names = tucked.iter().map(|&s| name(s)).collect::<Vec<_>>().join(" · ");
        let line = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(text::caption(names).width(Length::Fill).wrapping(iced::widget::text::Wrapping::None))
            .push(self.chevron(shown));
        let line = button::custom(line).class(style::flat()).padding([8, 14]).width(Length::Fill).on_press(Message::More);
        (container(line).clip(true).into(), Look::Flush)
    }

    /// A card's arrow: down when closed, turned up as it opens.
    fn chevron(&self, shown: f32) -> Element<'static, Message> {
        iced::widget::canvas(sky::Kept(sky::Chevron { turn: shown })).width(Length::Fixed(16.0)).height(Length::Fixed(16.0)).into()
    }

    /// Standard collapsible card header: layers `trailing` controls above a
    /// full-width toggle button so hover over the header fills edge-to-edge
    /// even beneath trailing buttons, while hovering a trailing button does not
    /// propagate to the parent toggle.
    fn collapsible_head<'a>(
        &self,
        content: Element<'a, Message>,
        trailing: impl IntoIterator<Item = Element<'a, Message>>,
        on_toggle: Message,
    ) -> Element<'a, Message> {
        Self::stacked_head(content, trailing, on_toggle, [12, 0], [0, 8, 0, 12], [0, 12])
    }

    fn stacked_head<'a>(
        content: Element<'a, Message>,
        trailing: impl IntoIterator<Item = Element<'a, Message>>,
        on_toggle: Message,
        content_pad: [u16; 2],
        with_trailing_pad: [u16; 4],
        bare_pad: [u16; 2],
    ) -> Element<'a, Message> {
        let trailing: Vec<Element<'a, Message>> = trailing.into_iter().collect();
        let has_trailing = !trailing.is_empty();
        let toggle_bg = button::custom(widget::space().width(Length::Fill).height(Length::Fill))
            .class(style::flat())
            .padding(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press(on_toggle);
        let row = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(container(content).padding(content_pad).width(Length::Fill))
            .extend(trailing);
        let top = if has_trailing {
            container(row).padding(with_trailing_pad)
        } else {
            container(row).padding(bare_pad)
        }
        .width(Length::Fill);
        iced::widget::Stack::new().push(top).push_under(toggle_bg).width(Length::Fill).into()
    }

    /// A refresh button: its arrow turns once when clicked, and on while `busy`.
    fn refresh_button(&self, key: &str, busy: bool, message: Message) -> Element<'static, Message> {
        let since = match self.spun {
            Some((s, at)) if s == key => at.elapsed().as_secs_f32(),
            _ => f32::MAX,
        };
        let turn = match () {
            _ if !self.prefs.animate => 0.0,
            _ if busy => self.opened.elapsed().as_secs_f32() * 6.0,
            _ if since < 0.7 => sky::ease(since, 0.7) * std::f32::consts::TAU,
            _ => 0.0,
        };
        button::custom(icon::icon(icon::from_name("view-refresh-symbolic").size(16).handle()).size(16).rotation(iced::Rotation::Floating(iced::Radians(turn))))
            .class(style::card_button())
            .padding(6)
            .on_press_maybe((!busy).then_some(message))
            .into()
    }

    /// A birthday's cake on `day`: today's sparkles a moment as the popup opens.
    fn cake(&self, day: jiff::civil::Date, on_accent: bool, width: f32, height: f32) -> Element<'static, Message> {
        let t = self.opened.elapsed().as_secs_f32();
        let sparkle = (self.prefs.animate && day == self.now.date() && t < sky::SPARKLE).then_some(t);
        iced::widget::canvas(sky::Kept(sky::Cake { on_accent, sparkle })).width(Length::Fixed(width)).height(Length::Fixed(height)).into()
    }

    /// A slow beat, 0 to 1, for what marks now.
    fn pulse(&self) -> Option<f32> {
        self.moving().map(|t| 0.5 + 0.5 * (t * 2.4).sin())
    }

    /// A weather icon: drawn and moving (`phase` seconds apart from the
    /// others), or the icon theme's.
    fn weather_icon(&self, condition: weather::Condition, day: bool, size: f32, color: Option<Color>, phase: f32) -> Element<'static, Message> {
        // A clear night's moon is drawn at tonight's phase, moving or not.
        let moonlit = !day && matches!(condition, weather::Condition::Clear | weather::Condition::PartlyCloudy);
        match self.beat().or(moonlit.then_some(0.0)) {
            Some(t) => iced::widget::canvas(sky::Kept(sky::Glyph { condition, day, t: t + phase, color, moon: crate::moon::phase(self.now.timestamp()) as f32 }))
                .width(Length::Fixed(size))
                .height(Length::Fixed(size))
                .into(),
            None => icon::from_name(condition.icon(day)).size(size as u16).into(),
        }
    }

    /// A temperature, whole or to a tenth.
    fn degrees(&self, t: f64) -> String {
        // Rounded first, and + 0.0, so -0.3 reads 0°, not -0°.
        if self.prefs.weather_decimals { format!("{:.1}°", (t * 10.0).round() / 10.0 + 0.0) } else { format!("{:.0}°", t.round() + 0.0) }
    }

    /// The weather read for the place at `index` (0 the main one), and when.
    pub(super) fn weather_at(&self, index: usize) -> Option<(&Weather, Option<Instant>)> {
        let Some(other) = index.checked_sub(1) else { return self.weather.as_ref().map(|w| (w, self.weather_read)) };
        let (at, w) = self.weather_others.get(&weather::key(self.prefs.weather_places.get(other)?))?;
        Some((w, Some(*at)))
    }

    pub(super) fn weather_view(&self) -> Element<'_, Message> {
        let count = self.prefs.weather_places.len() + 1;
        // Places removed meanwhile: the main one.
        let index = if self.weather_index < count { self.weather_index } else { 0 };
        let (w, read) = self.weather_at(index).unzip();
        self.weather_card(w, read.flatten(), index.checked_sub(1).map(|i| &self.prefs.weather_places[i]), index, count)
    }

    /// The weather card at one of `count` places; with more than one, a
    /// carousel: dots below, and the wheel or a swipe over it turns it.
    fn weather_card<'a>(
        &'a self,
        w: Option<&'a Weather>,
        read: Option<Instant>,
        other: Option<&'a weather::Place>,
        index: usize,
        count: usize,
    ) -> Element<'a, Message> {
        let carousel = |card: Element<'a, Message>| -> Element<'a, Message> {
            if count < 2 {
                return card;
            }
            wheel(card, Message::WeatherWheel).into()
        };
        let dots = || (count > 1).then(|| container(carousel_dots(count, index, Message::WeatherPlace)).center_x(Length::Fill).padding([0, 0, 8, 0]));
        let shown = self.openness("weather", self.prefs.weather_open);
        let Some(w) = w else {
            // Not yet read, offline, or no place found. Another place's: its name while it's read.
            let (said, again, reading) = match other {
                Some(place) => (place.label(), Message::WeatherPlace(index), self.weather_reading.contains(&weather::key(place))),
                None => (T.weather_unavailable.to_string(), Message::CheckWeather, false),
            };
            // A spinner while it's read; read again by hand once that failed.
            let mut row = widget::Row::new().spacing(8).align_y(Alignment::Center);
            row = if reading && self.prefs.animate {
                row.push(container(widget::progress_bar::indeterminate_circular().size(18.0)).center_x(Length::Fixed(24.0)))
            } else {
                row.push(icon::from_name("weather-overcast-symbolic").size(20))
            };
            row = row.push(
                widget::Column::new()
                    .spacing(2)
                    .push(text::heading(T.weather))
                    .push(text::caption(said))
                    .width(Length::Fill),
            );
            if !reading {
                row = row.push(button::icon(icon::from_name("view-refresh-symbolic")).class(style::card_button()).padding(4).on_press(again));
            }
            let row = container(row).padding(12);
            // In a card the size of the one turned from, open or closed, so
            // nothing jumps up and back while it's read.
            let card: Element<'a, Message> = match self.weather_at(self.weather_before).filter(|_| self.weather_before != index) {
                Some((before, read)) => iced::widget::Stack::new()
                    .push(room(self.weather_card(Some(before), read, None, self.weather_before, 1)))
                    .push(if shown <= 0.0 { row.center_y(Length::Fill) } else { row })
                    .into(),
                None => row.into(),
            };
            return carousel(widget::Column::new().push(card).push_maybe(dots()).into());
        };
        let place_now = self.place_now(w, read);
        let wind = w.wind_unit();
        let mut line = vec![w.place.clone()];
        // Near sunrise or sunset, how long till it.
        if let Some((rising, minutes)) = weather::countdown(place_now, &w.days) {
            line.push(format!("{} {}", if rising { T.sunrise_in } else { T.sunset_in }, crate::pomodoro::hours_minutes(minutes)));
        }
        for detail in Detail::ALL.into_iter().filter(|d| self.prefs.weather_details.contains(d)) {
            line.push(match detail {
                Detail::FeelsLike => format!("{} {}", T.feels_like, self.degrees(w.feels_like)),
                Detail::Wind => format!("{} {:.0} {wind}", T.wind, w.wind),
                Detail::Humidity => format!("{} {}%", T.humidity, w.humidity),
                Detail::Uv => format!("UV {:.0}", w.uv),
                Detail::Sun => match w.days.first().and_then(|d| d.sunrise.zip(d.sunset)) {
                    Some((up, down)) => format!("↑ {}  ↓ {}", i18n::clock(up.time()), i18n::clock(down.time())),
                    None => continue,
                },
            });
        }
        let head = self.collapsible_head(
            widget::Row::new()
                .spacing(12)
                .align_y(Alignment::Center)
                .push(self.weather_icon(w.condition, w.day, 40.0, None, 0.0))
                .push(
                    widget::Column::new()
                        .push(
                            widget::Row::new()
                                .spacing(8)
                                .align_y(Alignment::Center)
                                .push(text::title3(self.degrees(w.temperature)))
                                .push(text::body(condition_name(w.condition))),
                        )
                        .push(text::caption(line.join(" · ")))
                        .width(Length::Fill),
                )
                .push(self.chevron(shown))
                .into(),
            [],
            Message::ToggleWeather,
        );
        let whole = self.prefs.weather_scenery == Scenery::Card;
        let head: Element<'_, Message> = if whole { head } else { self.backdrop(w, read, head) };
        if shown <= 0.0 {
            let card = widget::Column::new().push(head).push_maybe(dots()).into();
            return carousel(if whole { self.backdrop(w, read, card) } else { card });
        }
        // The card's inside: the column's real width, less outer/inner padding.
        let inside = (self.section_width(Section::Weather) - if self.prefs.islands { 0.0 } else { 28.0 } - 24.0).max(120.0);
        let hours = &w.hours[..w.hours.len().min(self.prefs.weather_hours as usize)];
        let mut column = widget::Column::new();
        if let Some(air) = self.air_row(w) {
            column = column.push(container(air).padding([0, 12, 8, 12]));
        }
        if self.prefs.weather_hourly && !hours.is_empty() {
            let hours = match self.prefs.weather_style {
                HourStyle::Strip => self.hour_strip(w, hours, place_now, inside),
                HourStyle::Bar => self.hour_bar(w, hours, place_now, inside),
            };
            column = column.push(container(hours).padding([0, 12, 8, 12])).push(widget::divider::horizontal::light());
        }
        let body = column.push(container(self.day_list(w)).padding([8, 12, 12, 12]));
        let card = widget::Column::new().push(head).push(fold(body.into(), shown, 300.0)).push_maybe(dots()).into();
        carousel(if whole { self.backdrop(w, read, card) } else { card })
    }

    /// The place's time now: by its offset, or the forecast's plus since it
    /// was asked for.
    /// The place's time now: by its offset from UTC, or else the
    /// forecast's time plus since it was asked for (`read`: that place's).
    fn place_now(&self, w: &Weather, read: Option<Instant>) -> civil::DateTime {
        match w.offset {
            Some(offset) => offset.to_datetime(jiff::Timestamp::now()),
            None => read.and_then(|r| w.at.checked_add(r.elapsed()).ok()).unwrap_or(w.at),
        }
    }

    /// The air quality's dot and word, and today's pollen as chips; none
    /// when there's nothing to show (pollen outside Europe).
    fn air_row<'a>(&self, w: &'a Weather) -> Option<Element<'a, Message>> {
        let air = w.air.as_ref()?;
        let mut row = widget::Row::new().spacing(6).align_y(Alignment::Center);
        let mut any = false;
        if let Some(aqi) = air.aqi.filter(|_| self.prefs.weather_air) {
            let band = crate::air::band(aqi);
            let [r, g, b] = crate::air::band_color(band);
            let dot = container(iced::widget::Space::new().width(Length::Fixed(10.0)).height(Length::Fixed(10.0))).class(
                theme::Container::custom(move |_| container::Style {
                    background: Some(Color::from_rgb8(r, g, b).into()),
                    border: iced::Border { radius: 5.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
            row = row.push(dot).push(text::caption(format!("{} {aqi:.0} · {}", T.aqi, crate::air::band_word(band))));
            any = true;
        }
        if self.prefs.weather_pollen {
            for (pollen, level) in air.present() {
                let chip = text::caption(format!("{} · {}", pollen.name(), level.word()));
                row = row.push(container(chip).padding([2, 8]).class(style::icon_box(false)));
                any = true;
            }
        }
        any.then(|| row.wrap().vertical_spacing(4).into())
    }

    /// The weather now moving faintly behind its card, closed or open.
    fn backdrop<'a>(&self, w: &Weather, read: Option<Instant>, card: Element<'a, Message>) -> Element<'a, Message> {
        let Some(t) = self.beat().filter(|_| self.prefs.weather_scenery != Scenery::Off) else { return card };
        let at = self.place_now(w, read);
        let today = w.days.first();
        let near = |moment: Option<jiff::civil::DateTime>| moment.map_or(0.0, |m| sky::twilight(at.duration_since(m).as_secs_f32() / 60.0));
        let (dawn, dusk) = (near(today.and_then(|d| d.sunrise)), near(today.and_then(|d| d.sunset)));
        container(
            iced::widget::Stack::new().push(card).push_under(
                iced::widget::canvas(sky::Kept(sky::Backdrop { condition: w.condition, day: w.day, t, dawn, dusk })).width(Length::Fill).height(Length::Fill),
            ),
        )
        .clip(true)
        .into()
    }

    /// The hours in columns, clock-weather-card's strip: now first, sunrises
    /// and sunsets between, five at a time, scrolled sideways.
    fn hour_strip<'a>(&'a self, w: &'a Weather, hours: &'a [weather::Hour], place_now: civil::DateTime, inside: f32) -> Element<'a, Message> {
        let cell = (inside - 4.0 * 4.0) / 5.0;
        let measure = self.prefs.weather_hour_measure;
        let pulse = self.pulse();
        let column = |label: String, image: Element<'a, Message>, temperature: String, below: String, now: bool| -> Element<'a, Message> {
            let column = widget::Column::new()
                .spacing(2)
                .padding([4, 0])
                .align_x(Alignment::Center)
                .width(Length::Fixed(cell))
                .push(text::caption(label).wrapping(iced::widget::text::Wrapping::None))
                .push(image)
                .push(text::body(temperature));
            let column = if measure == Measure::Off { column } else { column.push(text::caption(below).wrapping(iced::widget::text::Wrapping::None)) };
            if !now {
                return column.into();
            }
            // Now, set apart in the accent, glowing with the beat.
            container(column)
                .class(theme::Container::custom(move |theme| {
                    let accent = Color::from(theme.cosmic().accent_color());
                    container::Style {
                        background: Some(Color { a: 0.14 + 0.06 * pulse.unwrap_or(0.0), ..accent }.into()),
                        border: iced::Border { radius: 10.0.into(), ..Default::default() },
                        ..Default::default()
                    }
                }))
                .into()
        };
        let now = place_now;
        let suns: Vec<(civil::DateTime, bool)> = if self.prefs.weather_sun {
            w.days.iter().flat_map(|d| [d.sunrise.map(|t| (t, true)), d.sunset.map(|t| (t, false))]).flatten().collect()
        } else {
            Vec::new()
        };
        let mut row = widget::Row::new().spacing(4).padding([0, 0, 10, 0]);
        for (i, h) in hours.iter().enumerate() {
            let (label, condition, day, temperature) = if i == 0 {
                (T.now.to_string(), w.condition, w.day, w.temperature)
            } else {
                (i18n::clock(h.at.time()), h.condition, h.day, h.temperature)
            };
            row = row.push(column(
                label,
                self.weather_icon(condition, day, 22.0, None, i as f32 * 0.4),
                self.degrees(temperature),
                written(measure, figure(measure, std::slice::from_ref(h)), w),
                i == 0,
            ));
            let end = h.at.saturating_add(jiff::Span::new().hours(1));
            for &(at, rising) in suns.iter().filter(|(at, _)| h.at <= *at && *at < end && now < *at) {
                row = row.push(column(i18n::clock(at.time()), icon::icon(icons::sun(rising)).size(22).into(), String::new(), String::new(), false));
            }
        }
        widget::scrollable::horizontal(row).into()
    }

    /// The hours as one bar colored by the weather, lovelace-hourly-weather's,
    /// labeled under it every few hours.
    fn hour_bar<'a>(&'a self, w: &'a Weather, hours: &'a [weather::Hour], place_now: civil::DateTime, inside: f32) -> Element<'a, Message> {
        use weather::Condition;
        let n = hours.len();
        // Stretches of one weather; night only changes a clear or partly cloudy sky.
        let mut spans: Vec<(Condition, bool, usize)> = Vec::new();
        for h in hours {
            match spans.last_mut() {
                Some((c, day, len)) if *c == h.condition && (*day == h.day || !matches!(c, Condition::Clear | Condition::PartlyCloudy)) => *len += 1,
                _ => spans.push((h.condition, h.day, 1)),
            }
        }
        // Filled in from the left as it grows in: in hundredths of an hour.
        let whole = n as u16 * 100;
        let shown = (whole as f32 * self.grown()).round() as u16;
        let mut start = 0u16;
        let visible: Vec<(Condition, bool, usize, u16)> = spans
            .iter()
            .filter_map(|&(c, day, len)| {
                let part = shown.saturating_sub(start).min(len as u16 * 100);
                start += len as u16 * 100;
                (part > 0).then_some((c, day, len, part))
            })
            .collect();
        let palette = self.prefs.weather_palette;
        let active = cosmic::theme::active();
        let last = visible.len().saturating_sub(1);
        let mut bar = widget::Row::new().height(Length::Fixed(28.0));
        for (i, &(condition, day, len, part)) in visible.iter().enumerate() {
            let width = inside * len as f32 / n as f32;
            let name = condition_name(condition);
            let ink = style::readable(style::sky(condition, day, palette, &active));
            let label: Element<'_, Message> = match self.prefs.weather_bar_label {
                BarLabel::Name if width > name.chars().count() as f32 * 7.0 + 8.0 => {
                    text::caption(name).wrapping(iced::widget::text::Wrapping::None).into()
                }
                BarLabel::Icon if width >= 22.0 => self.weather_icon(condition, day, 18.0, Some(ink), i as f32 * 0.5),
                _ => widget::space().into(),
            };
            let radius = match (i == 0, i == last) {
                (true, true) => [8.0; 4],
                (true, false) => [8.0, 0.0, 0.0, 8.0],
                (false, true) => [0.0, 8.0, 8.0, 0.0],
                (false, false) => [0.0; 4],
            };
            bar = bar.push(
                container(label)
                    .center_x(Length::FillPortion(part))
                    .center_y(Length::Fill)
                    .clip(true)
                    .class(theme::Container::custom(move |theme| {
                        let background = style::sky(condition, day, palette, theme);
                        container::Style {
                            background: Some(background.into()),
                            text_color: Some(style::readable(background)),
                            icon_color: Some(style::readable(background)),
                            border: iced::Border { radius: radius.into(), ..Default::default() },
                            ..Default::default()
                        }
                    })),
            );
        }
        let rest = |row: widget::Row<'a, Message, cosmic::Theme>| if shown < whole { row.push(widget::space().width(Length::FillPortion(whole - shown))) } else { row };
        let bar = rest(bar);
        // A sheen over the top, as of glass.
        let sheen = rest(widget::Row::new().height(Length::Fixed(28.0)).push(
            container(widget::space()).width(Length::FillPortion(shown.max(1))).height(Length::Fill).class(theme::Container::custom(|_| container::Style {
                background: Some(
                    iced::gradient::Linear::new(iced::Degrees(180.0))
                        .add_stop(0.0, Color::from_rgba(1.0, 1.0, 1.0, 0.22))
                        .add_stop(0.55, Color::from_rgba(1.0, 1.0, 1.0, 0.0))
                        .into(),
                ),
                border: iced::Border { radius: 8.0.into(), ..Default::default() },
                ..Default::default()
            })),
        ));
        // Now, a line glowing with the beat, as far into this hour as it is (in the place's local time).
        let into = (place_now - hours[0].at).get_minutes() as f32 + (place_now - hours[0].at).get_hours() as f32 * 60.0;
        let at = ((into / 60.0).clamp(0.0, 1.0) * 100.0) as u16;
        let pulse = self.pulse().unwrap_or(0.5);
        let line = container(widget::space()).width(Length::Fixed(3.0)).height(Length::Fill).class(theme::Container::custom(move |theme| container::Style {
            background: Some(Color::WHITE.into()),
            border: iced::Border { radius: 1.5.into(), width: 0.5, color: theme.cosmic().on_bg_color().into() },
            shadow: iced::Shadow {
                color: Color { a: 0.5 + 0.4 * pulse, ..Color::from(theme.cosmic().accent_color()) },
                offset: iced::Vector::ZERO,
                blur_radius: 3.0 + 6.0 * pulse,
            },
            ..Default::default()
        }));
        let mut now = widget::Row::new().height(Length::Fixed(28.0));
        if at > 0 {
            now = now.push(widget::space().width(Length::FillPortion(at)));
        }
        let now = now.push(line).push(widget::space().width(Length::FillPortion(whole - at)));
        let mut layers = iced::widget::Stack::new().push(bar).push(sheen);
        if shown >= whole {
            layers = layers.push(now);
        }
        // A label every so many hours, at least 44 px apart so they don't run together.
        let every = (self.prefs.weather_label_every.max(1) as usize).max((n as f32 * 44.0 / inside).ceil() as usize);
        let measure = self.prefs.weather_hour_measure;
        let mut labels = widget::Row::new().padding([2, 0, 0, 0]);
        for group in hours.chunks(every) {
            let first = &group[0];
            let label = if first.at.hour() == 0 { i18n::weekday_short(first.at.date()) } else { i18n::clock(first.at.time()) };
            let tick = container(widget::space()).width(Length::Fixed(1.0)).height(Length::Fixed(5.0)).class(theme::Container::custom(|theme| container::Style {
                background: Some(Color { a: 0.35, ..Color::from(theme.cosmic().on_bg_color()) }.into()),
                ..Default::default()
            }));
            let mut cell = widget::Column::new()
                .spacing(2)
                .width(Length::FillPortion(group.len() as u16))
                .push(tick)
                .push(text::caption(label).wrapping(iced::widget::text::Wrapping::None));
            if self.prefs.weather_bar_temperatures {
                cell = cell.push(text::body(self.degrees(first.temperature)).wrapping(iced::widget::text::Wrapping::None));
            }
            if measure != Measure::Off {
                cell = cell.push(text::caption(written(measure, figure(measure, group), w)).wrapping(iced::widget::text::Wrapping::None));
            }
            labels = labels.push(cell);
        }
        widget::Column::new().push(layers).push(labels).into()
    }

    /// The days in rows, clock-weather-card's list: each one's low to high on
    /// one scale, or its rain, wind or sun from nothing.
    fn day_list<'a>(&'a self, w: &'a Weather) -> Element<'a, Message> {
        let days = &w.days[..w.days.len().min(self.prefs.weather_days.clamp(1, 8) as usize)];
        let measure = self.prefs.weather_day_measure;
        let value = |d: &weather::Day| match measure {
            Measure::Chance => d.chance as f64,
            Measure::Amount => d.precipitation,
            Measure::Wind => d.wind,
            Measure::Uv => d.uv,
            _ => 0.0,
        };
        let temperature = !matches!(measure, Measure::Chance | Measure::Amount | Measure::Wind | Measure::Uv);
        let (low, high) = if temperature {
            days.iter().fold((f64::MAX, f64::MIN), |(lo, hi), d| (lo.min(d.low), hi.max(d.high)))
        } else {
            (0.0, days.iter().map(value).fold(0.0, f64::max))
        };
        let portion = move |x: f64| if high > low { ((x - low) / (high - low) * 1000.0).round().clamp(0.0, 1000.0) as u16 } else { 0 };
        let today = self.now.date();
        let palette = self.prefs.weather_palette;
        let (grow, pulse) = (self.grown(), self.pulse());
        let mut list = widget::Column::new().spacing(2);
        for (i, d) in days.iter().enumerate() {
            let name = if d.date == today { T.today.to_string() } else { i18n::weekday_short(d.date) };
            let mut row = widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .height(Length::Fixed(28.0))
                .push(container(text::body(name).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fixed(48.0)).clip(true))
                .push(self.weather_icon(d.condition, true, 22.0, None, i as f32 * 0.6));
            if temperature {
                let (from, to, fahrenheit) = (d.low, d.high, w.fahrenheit);
                let fill = move |theme: &cosmic::Theme| style::temperatures(from, to, (low, high), fahrenheit, palette, theme);
                let dot = (self.prefs.weather_now_dot && d.date == today).then(|| portion(w.temperature));
                row = row
                    .push(text::body(self.degrees(d.low)).wrapping(iced::widget::text::Wrapping::None).width(Length::Fixed(42.0)).align_x(Alignment::End))
                    .push(track(portion(d.low), portion(d.high), fill, dot.map(|at| (at, pulse)), grow))
                    .push(text::body(self.degrees(d.high)).wrapping(iced::widget::text::Wrapping::None).width(Length::Fixed(42.0)));
            } else {
                let v = value(d);
                row = row
                    .push(track(0, portion(v), |theme| Color::from(theme.cosmic().accent_color()).into(), None, grow))
                    .push(text::body(written_always(measure, v, w)).width(Length::Fixed(64.0)).align_x(Alignment::End));
            }
            // Today set apart, faintly.
            let today_row = d.date == today;
            list = list.push(container(row).padding([0, 6]).class(theme::Container::custom(move |theme| container::Style {
                background: today_row.then(|| Color { a: 0.06, ..Color::from(theme.cosmic().on_bg_color()) }.into()),
                border: iced::Border { radius: 8.0.into(), ..Default::default() },
                ..Default::default()
            })));
        }
        list.into()
    }

    pub(super) fn notifications_view(&self) -> Element<'_, Message> {
        let shown = self.openness("notifications", self.prefs.notifications_open);
        let count = self.notifications.len();
        let clear = (count > 0).then(|| header_tip_button("user-trash-full-symbolic", T.clear_all, Some(Message::NotificationsClear)));
        let head = self.collapsible_head(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push({
                    // With something to read, the bell rings as the popup opens.
                    let p = (self.opened.elapsed().as_secs_f32() - 0.3) / 0.9;
                    let ring = if count > 0 && self.prefs.animate && (0.0..1.0).contains(&p) { (p * std::f32::consts::PI * 6.0).sin() * 0.4 * (1.0 - p) } else { 0.0 };
                    icon::icon(icon::from_name(if count > 0 { "notification-new-symbolic" } else { "notification-symbolic" }).size(18).handle())
                        .size(18)
                        .rotation(iced::Rotation::Floating(iced::Radians(ring)))
                })
                .push(text::heading(T.notifications))
                .push(text::caption(if count > 0 { count.to_string() } else { String::new() }).width(Length::Fill))
                .push(self.chevron(shown))
                .into(),
            clear,
            Message::ToggleNotifications,
        );
        if shown <= 0.0 {
            return head;
        }
        let mut list = widget::Column::new().spacing(4).padding([0, 12, 12, 12]);
        if count == 0 {
            // A check mark drawing itself in as the popup opens.
            let done = if self.prefs.animate { sky::ease(self.opened.elapsed().as_secs_f32() - 0.3, 0.6) } else { 1.0 };
            let check = iced::widget::canvas(sky::Kept(sky::Check { done })).width(Length::Fixed(14.0)).height(Length::Fixed(14.0));
            list = list.push(
                container(widget::Row::new().spacing(6).align_y(Alignment::Center).push(check).push(text::caption(T.all_caught_up)))
                    .padding([0, 4, 4, 4]),
            );
        }
        // One app's several under its name, the newest shown and the rest folded.
        for group in notifications::groups(&self.notifications).into_iter().take(20) {
            let newest = group[0];
            if group.len() == 1 {
                list = list.push(self.notification_row(newest, true));
                continue;
            }
            let app = newest.app.as_str();
            let open = self.groups_open.contains(app);
            let shown = if self.group_toggled.as_deref() == Some(app) {
                self.openness("notification-group", open)
            } else if open {
                1.0
            } else {
                0.0
            };
            let head = Self::stacked_head(
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push_maybe(notification_icon(newest, 16))
                    .push(text::body(app).font(cosmic::font::bold()).width(Length::Fill).wrapping(iced::widget::text::Wrapping::None))
                    .push(text::caption(group.len().to_string()))
                    .push(self.chevron(shown))
                    .into(),
                [
                    header_tip_button(
                        "notification-disabled-symbolic",
                        i18n::using("mute-app", std::slice::from_ref(&newest.app)),
                        Some(Message::NotificationMute(newest.app.clone())),
                    ),
                    header_tip_button(
                        "edit-clear-all-symbolic",
                        T.dismiss_app,
                        Some(Message::NotificationsDismissApp(newest.app.clone())),
                    ),
                ],
                Message::NotificationGroup(newest.app.clone()),
                [4, 0],
                [0, 6, 0, 8],
                [0, 8],
            );
            let mut column = widget::Column::new().spacing(4).push(head).push(self.notification_row(newest, false));
            if shown > 0.0 {
                let rest = group[1..].iter().fold(widget::Column::new().spacing(4), |c, n| c.push(self.notification_row(n, false)));
                column = column.push(fold(rest.into(), shown, 80.0 * (group.len() - 1) as f32));
            }
            list = list.push(column);
        }
        widget::Column::new().push(head).push(fold(list.into(), shown, 400.0)).into()
    }

    /// A notification: a click opens it; small buttons put it off, mute its
    /// app (when on its own) or dismiss it.
    fn notification_row<'a>(&'a self, n: &'a Notification, alone: bool) -> Element<'a, Message> {
        let when = jiff::Timestamp::try_from(n.time)
            .ok()
            .map(|t| t.to_zoned_datetime(self.now.time_zone().clone()))
            .map(|z| if z.date() == self.now.date() { i18n::clock(z.time()) } else { i18n::short_date(z.date()) })
            .unwrap_or_default();
        // Laid out as in COSMIC's applet: its icon (if it has one), app and
        // time on a line with the buttons; what it says below.
        let mut head = widget::Row::new().spacing(8).align_y(Alignment::Center);
        if let Some(icon) = notification_icon(n, 16) {
            head = head.push(icon);
        }
        head = head
            .push(text::caption(n.app.as_str()).width(Length::Fill).wrapping(iced::widget::text::Wrapping::None))
            .push(text::caption(when));
        let mut info = widget::Column::new().spacing(2).push(text::body(n.summary.as_str()).width(Length::Fill));
        if !n.body.is_empty() {
            info = info.push(text::caption(n.body.as_str()).width(Length::Fill));
        }
        // Its app's own actions; a kept one's are the daemon's no more.
        let mut actions: Vec<Element<'_, Message>> = n
            .actions
            .iter()
            .filter(|(key, label)| !n.restored && key != "default" && key != "inline-reply" && !label.is_empty())
            .take(3)
            .map(|(key, label)| {
                button::text(label.as_str()).class(style::card_button()).height(24).padding([0, 6]).on_press(Message::NotificationAction(n.key, key.clone())).into()
            })
            .collect();
        if let Some(code) = n.otp.as_deref() {
            let icon_name = flourish::copy_icon(self.copied.as_ref(), code);
            actions.push(
                button::text(format!("{} · {code}", T.copy_code))
                    .leading_icon(icons::named(icon_name))
                    .class(style::card_button())
                    .height(24)
                    .padding([0, 6])
                    .on_press(Message::CopyCode(code.to_string()))
                    .into(),
            );
        }
        if !actions.is_empty() {
            info = info.push(widget::flex_row(actions).row_spacing(4).column_spacing(4));
        }
        let mut buttons = widget::Row::new()
            .spacing(2)
            .align_y(Alignment::Center)
            .push(small_button("alarm-symbolic", T.snooze_hour.to_string(), Message::NotificationSnooze(n.key)));
        if alone && !n.app.is_empty() {
            buttons = buttons.push(small_button("notification-disabled-symbolic", i18n::using("mute-app", &[n.app.clone()]), Message::NotificationMute(n.app.clone())));
        }
        buttons = buttons.push(button::icon(icon::from_name("window-close-symbolic")).class(style::card_button()).padding(5).on_press(Message::NotificationDismiss(n.key)));
        let row_bg = button::custom(widget::space().width(Length::Fill).height(Length::Fill))
            .class(style::flat())
            .padding(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press(Message::NotificationOpen(n.key));
        let content = container(widget::Column::new().spacing(2).push(head.push(buttons)).push(info))
            .padding(8)
            .width(Length::Fill);
        let card = iced::widget::Stack::new().push(content).push_under(row_bg).width(Length::Fill);
        // Just come: unfolding into the list.
        let shown = match self.notified {
            Some((key, at)) if key == n.key && self.prefs.animate => sky::ease(at.elapsed().as_secs_f32(), 0.35),
            _ => 1.0,
        };
        fold(card.into(), shown, 80.0)
    }

    /// Sound on a card: output and microphone levels, each with its device
    /// (a click lists the others), and the apps playing, folded away.
    pub(super) fn sound_card(&self) -> Element<'_, Message> {
        let device = |list: &[audio::Output], inputs: bool| {
            let current = list.iter().find(|d| d.default).map_or("", |d| d.description.as_str());
            let shown = self.openness(if inputs { "inputs" } else { "outputs" }, self.picking == Some(inputs));
            let icon_name = if inputs { "audio-input-microphone-symbolic" } else { "audio-speakers-symbolic" };
            let mut column = widget::Column::new().push(
                button::custom(
                    widget::Row::new()
                        .spacing(8)
                        .align_y(Alignment::Center)
                        .push(icon::from_name(icon_name).size(14))
                        .push(container(text::caption(current.to_string()).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                        .push(self.chevron(shown)),
                )
                .class(style::flat())
                .padding([4, 4])
                .width(Length::Fill)
                .on_press(Message::Picking(inputs)),
            );
            if shown > 0.0 {
                let mut devices = widget::Column::new();
                for d in list {
                    let pick = if inputs { Message::Input(d.name.clone()) } else { Message::Output(d.name.clone()) };
                    devices = devices.push(self.card_item(named(icon_name), d.description.clone(), None, d.default, Some(pick)));
                }
                column = column.push(fold(devices.into(), shown, list.len() as f32 * 44.0));
            }
            column
        };
        let level = |icon: &'static str, mute: Message, value: f32, set: fn(f32) -> Message| {
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(button::icon(icon::from_name(icon)).class(style::card_button()).padding(6).on_press(mute))
                .push(wheeled(widget::slider(0.0..=1.0, value, set).step(0.01_f32).on_release(Message::Released).into(), value, 0.0, 0.05, set))
                .push(percent(value))
        };
        let mut column = self
            .card_head(named("audio-volume-high-symbolic"), T.section_audio, None)
            .spacing(6)
            .push(level(volume_icon(self.audio.muted, self.audio.volume), Message::Mute, self.audio.volume, Message::Volume))
            .push(device(&self.audio.outputs, false));
        if !self.audio.inputs.is_empty() {
            let mic = if self.audio.mic_muted { "microphone-sensitivity-muted-symbolic" } else { "audio-input-microphone-symbolic" };
            column = column
                .push(level(mic, Message::TileClick(Tile::Mic), self.audio.mic_volume, Message::MicVolume))
                .push(device(&self.audio.inputs, true));
        }
        column.push(self.mixer()).into()
    }

    /// The processor (with its last minute or so), the memory, the graphics
    /// card and disks where known, the network (its last minute too).
    pub(super) fn system_view(&self) -> Element<'_, Message> {
        let line = |image: icon::Handle, label: String, value: String| {
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::icon(image).size(16))
                .push(container(text::body(label).font(cosmic::font::bold()).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                .push(text::caption(value))
        };
        let metric = |head: widget::Row<'static, Message, cosmic::Theme>, bar: Element<'static, Message>| {
            widget::Column::new().spacing(3).push(head).push(bar)
        };
        // The newest on the right, each second or two a bar.
        let grow = self.intro();
        let history = iced::widget::canvas(sky::Kept(sky::Curve { values: self.cpu_history.iter().copied().collect(), grow }))
            .width(Length::Fill)
            .height(Length::Fixed(32.0));
        let (used, total) = self.sample.map_or((0, 1), |s| s.memory);
        let (s, fahrenheit) = (&self.sensors, self.prefs.fahrenheit());
        // "12% · 66 °C": the load, and the heat where it's known.
        let busy = |load: f32, temp: Option<f32>| {
            let mut value = format!("{:.0}%", load * 100.0 * grow);
            if let Some(t) = temp {
                value += &format!(" · {}", system::degrees(t, fahrenheit));
            }
            value
        };
        let mut column = self
            .card_head(named("utilities-system-monitor-symbolic"), T.section_system, None)
            .spacing(8)
            .push(metric(line(icons::cpu(), "CPU".into(), busy(self.load.cpu, s.cpu_temp)), history.into()))
            .push(metric(
                line(icons::memory(), "RAM".into(), system::gigabytes((used, total))),
                widget::determinate_linear(used as f32 / total.max(1) as f32 * grow).width(Length::Fill).into(),
            ));
        if let Some((su, st)) = self.sample.and_then(|s| s.swap) {
            column = column.push(metric(
                line(icons::memory(), "Swap".into(), system::gigabytes((su, st))),
                widget::determinate_linear(su as f32 / st.max(1) as f32 * grow).width(Length::Fill).into(),
            ));
        }
        // One row a card; named by its maker only when there's more than one.
        for gpu in &s.gpus {
            let name = if s.gpus.len() > 1 { format!("{} GPU", gpu.name) } else { "GPU".into() };
            let value = match (gpu.asleep, gpu.busy) {
                (true, _) => T.off.to_string(),
                (false, Some(b)) => busy(b, gpu.temp),
                (false, None) => gpu.temp.map(|t| system::degrees(t, fahrenheit)).unwrap_or_default(),
            };
            match gpu.busy {
                Some(b) => {
                    column = column.push(metric(
                        line(named("video-display-symbolic"), name, value),
                        widget::determinate_linear(b * grow).width(Length::Fill).into(),
                    ));
                }
                None => column = column.push(line(named("video-display-symbolic"), name, value)),
            }
        }
        for d in &self.disks {
            let usage_text = text::caption(system::gigabytes((d.used, d.total)));
            let usage_text = if d.high() {
                usage_text.class(theme::Text::Custom(|theme| iced::widget::text::Style {
                    color: Some(theme.cosmic().destructive_color().into()),
                    ..Default::default()
                }))
            } else {
                usage_text
            };
            let head = widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::icon(named("drive-harddisk-system-symbolic")).size(16))
                .push(container(text::body(d.mount.clone()).font(cosmic::font::bold()).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                .push(usage_text);
            column = column.push(metric(
                head,
                widget::determinate_linear(d.used as f32 / d.total.max(1) as f32 * grow).width(Length::Fill).into(),
            ));
        }
        // Against the busiest of the last minute, at least 10 kB/s: a
        // trickle stays low.
        let most = self.net_history.iter().copied().fold(10e3, f64::max);
        let traffic = iced::widget::canvas(sky::Kept(sky::Curve { values: self.net_history.iter().map(|b| (b / most) as f32).collect(), grow }))
            .width(Length::Fill)
            .height(Length::Fixed(24.0));
        let mut meta = Vec::new();
        if let Some(up) = self.sample.and_then(|s| s.uptime_secs) {
            meta.push(format!("{}: {}", T.uptime, system::format_uptime(up)));
        }
        if let Some((l1, l5, l15)) = self.sample.and_then(|s| s.load_avg) {
            meta.push(format!("{l1:.2} {l5:.2} {l15:.2}"));
        }
        column = column.push(metric(
            widget::Row::new()
                .spacing(6)
                .align_y(Alignment::Center)
                .push(icon::from_name("go-down-symbolic").size(16))
                .push(text::caption(system::rate(self.load.down)).width(Length::Fill))
                .push(icon::from_name("go-up-symbolic").size(16))
                .push(text::caption(system::rate(self.load.up))),
            traffic.into(),
        ));
        if !meta.is_empty() {
            column = column.push(text::caption(meta.join(" · ")));
        }
        column
            .push(widget::divider::horizontal::light())
            .push(
                widget::Row::new()
                    .spacing(4)
                    .align_y(Alignment::Center)
                    .push(icon::from_name("system-run-symbolic").size(16))
                    .push(container(text::body(T.processes).font(cosmic::font::bold()).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                    .push(choice("CPU", !self.processes_by_memory, Message::ProcessesBy(false)))
                    .push(choice("RAM", self.processes_by_memory, Message::ProcessesBy(true))),
            )
            .push(self.processes.iter().fold(widget::Column::new().spacing(2), |column, p| {
                let usage = if self.processes_by_memory {
                    format!("{:.0} MB", p.memory as f64 / 1024.0)
                } else {
                    format!("{:.0}%", p.cpu)
                };
                column.push(
                    widget::Row::new()
                        .spacing(6)
                        .align_y(Alignment::Center)
                        .push(container(text::body(p.name.clone()).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                        .push(text::caption(usage))
                        .push(self.end_button(p.own.then_some(p.pid))),
                )
            }))
            .into()
    }

    /// An action that (if `ask`) asks first: its button, then "Sure?" and a
    /// way back.
    pub(super) fn guarded(&self, key: String, icon_name: &'static str, tip: &'static str, message: Option<Message>, ask: bool) -> Element<'_, Message> {
        self.guarded_button(key, icon_name, tip, message, ask, false)
    }

    fn guarded_button(&self, key: String, icon_name: &'static str, tip: &'static str, message: Option<Message>, ask: bool, in_header: bool) -> Element<'_, Message> {
        let make_tip = |msg| {
            if in_header {
                header_tip_button(icon_name, tip, msg)
            } else {
                tip_button(icon_name, tip, msg)
            }
        };
        if !ask {
            return make_tip(message);
        }
        match message {
            Some(message) if self.confirming.as_deref() == Some(key.as_str()) => widget::Row::new()
                .spacing(2)
                .align_y(Alignment::Center)
                .push(button::destructive(T.sure).on_press(message))
                .push(button::icon(icon::from_name("window-close-symbolic")).class(style::card_button()).padding(4).on_press(Message::Confirm(None)))
                .into(),
            message => make_tip(message.map(|_| Message::Confirm(Some(key)))),
        }
    }

    /// Ending a process: asked first; nothing for one that isn't the user's.
    pub(super) fn end_button(&self, pid: Option<u32>) -> Element<'_, Message> {
        match pid {
            Some(pid) => self.guarded(format!("end:{pid}"), "process-stop-symbolic", T.end_process, Some(Message::End(pid)), true),
            None => widget::space().width(Length::Fixed(28.0)).into(),
        }
    }

    /// SSH: a destination typed, the ones used lately, the config's hosts.
    pub(super) fn ssh_view(&self) -> Element<'_, Message> {
        let input = self.ssh_input.trim().to_lowercase();
        let mut column = widget::Column::new()
            .spacing(4)
            .push(
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(icon::from_name("network-server-symbolic").size(18))
                    .push(text::heading("SSH")),
            )
            .push(
                widget::text_input("user@host", self.ssh_input.as_str())
                    .on_input(Message::SshInput)
                    .on_submit(|text| Message::Ssh(text)),
            );
        let row = |name: String, target: String| {
            button::custom(
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(icon::from_name("utilities-terminal-symbolic").size(16))
                    .push(widget::Column::new().push(text::body(name.clone())).push(text::caption(target)).width(Length::Fill)),
            )
            .class(style::flat())
            .padding([4, 8])
            .width(Length::Fill)
            .on_press(Message::Ssh(name))
        };
        let mut any = false;
        for recent in self.prefs.recent_ssh.iter().filter(|r| r.to_lowercase().contains(&input)) {
            let target = self.ssh_hosts.iter().find(|h| h.name == *recent).map_or(String::new(), |h| h.target.clone());
            column = column.push(row(recent.clone(), target));
            any = true;
        }
        for host in self.ssh_hosts.iter().filter(|h| {
            !self.prefs.recent_ssh.contains(&h.name) && (h.name.to_lowercase().contains(&input) || h.target.to_lowercase().contains(&input))
        }) {
            column = column.push(row(host.name.clone(), host.target.clone()));
            any = true;
        }
        if !any {
            column = column.push(text::caption(T.ssh_hint));
        }
        column.into()
    }

    /// The ports something listens on: who, to open, to end.
    pub(super) fn ports_view(&self) -> Element<'_, Message> {
        let mut column = widget::Column::new().spacing(4).push(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::from_name("network-transmit-receive-symbolic").size(18))
                .push(text::heading(T.section_ports).width(Length::Fill))
                .push(self.refresh_button("ports", false, Message::PortsRefresh)),
        );
        column = column.push(widget::text_input(T.search_ports, self.ports_query.as_str()).on_input(Message::PortsQuery));
        let shown = dev::find_ports(&self.ports, &self.ports_query);
        if shown.is_empty() {
            column = column.push(text::caption(T.no_ports));
        }
        for p in shown {
            // What a well-known one is for, and who listens where it's the user's.
            let what = dev::KNOWN.iter().find(|(n, _)| *n == p.port).map_or(String::new(), |(_, w)| format!("{w} · "));
            let who = p.process.as_ref().map_or(String::new(), |(name, pid)| format!("{name} ({pid}) · "));
            let who = format!("{what}{who}");
            column = column.push(
                widget::Row::new()
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .push(text::body(p.port.to_string()).font(cosmic::font::bold()).width(Length::Fixed(56.0)))
                    .push(container(text::caption(format!("{who}{}", p.address)).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                    // Where it may be a web server.
                    .push(if docker::not_web(p.port) {
                        Element::from(widget::space().width(Length::Fixed(28.0)))
                    } else {
                        widget::tooltip(
                            button::icon(icon::from_name("web-browser-symbolic"))
                                .class(style::card_button())
                                .padding(4)
                                .on_press(Message::OpenUrl(format!("http://localhost:{}", p.port))),
                            text::caption(T.open_port),
                            widget::tooltip::Position::Left,
                        )
                        .into()
                    })
                    .push(self.end_button(p.process.as_ref().map(|(_, pid)| *pid))),
            );
        }
        column.into()
    }

    /// libvirt's machines: their state, started, shut down, their screen.
    pub(super) fn vms_view(&self) -> Element<'_, Message> {
        let mut column = widget::Column::new().spacing(4).push(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::from_name("computer-symbolic").size(18))
                .push(text::heading(T.section_vms)),
        );
        let vms = self.vms.as_deref().unwrap_or_default();
        if vms.is_empty() {
            column = column.push(text::caption(T.no_vms));
        }
        for vm in vms {
            let busy = self.vms_busy.contains(&vm.name);
            let running = vm.running();
            column = column.push(
                widget::Row::new()
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .push(widget::Column::new().push(text::body(vm.name.clone())).push(text::caption(vm.state.clone())).width(Length::Fill))
                    .push_maybe(running.then(|| tip_button("video-display-symbolic", T.console, Some(Message::Console(vm.name.clone())))))
                    .push(if running {
                        self.guarded(
                            format!("shutdown:{}", vm.name),
                            "system-shutdown-symbolic",
                            T.shut_down,
                            (!busy).then(|| Message::VmAction("shutdown", vm.name.clone())),
                            true,
                        )
                    } else {
                        tip_button("media-playback-start-symbolic", T.start, (!busy).then(|| Message::VmAction("start", vm.name.clone())))
                    }),
            );
        }
        column.into()
    }

    /// KDE Connect's devices: battery, ring, ping, the clipboard sent, and
    /// the phone's latest notifications.
    pub(super) fn phone_view(&self) -> Element<'_, Message> {
        let mut column = widget::Column::new().spacing(4).push(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::from_name("phone-symbolic").size(18))
                .push(text::heading(T.section_phone)),
        );
        let devices = match &self.phone {
            None => return column.push(text::caption(T.phone_not_running)).into(),
            Some(devices) if devices.is_empty() => return column.push(text::caption(T.no_phone)).into(),
            Some(devices) => devices,
        };
        for d in devices {
            let mut about = widget::Column::new().push(text::body(d.name.as_str())).width(Length::Fill);
            if let Some((charge, charging)) = d.battery {
                about = about.push(
                    widget::Row::new()
                        .spacing(4)
                        .align_y(Alignment::Center)
                        .push(icon::icon(icons::battery(f64::from(charge), charging, false)).size(14))
                        .push(text::caption(format!("{charge}%"))),
                );
            }
            let id = || d.id.clone();
            column = column.push(
                widget::Row::new()
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .push(icon::from_name(if d.tablet { "tablet-symbolic" } else { "phone-symbolic" }).size(24))
                    .push(about)
                    .push_maybe(d.ring.then(|| tip_button("audio-volume-high-symbolic", T.phone_ring, Some(Message::PhoneSend(id(), "findmyphone", "ring")))))
                    .push_maybe(d.ping.then(|| tip_button("mail-send-symbolic", T.phone_ping, Some(Message::PhoneSend(id(), "ping", "sendPing")))))
                    .push_maybe(d.share.then(|| tip_button("edit-paste-symbolic", T.phone_send_clipboard, Some(Message::PhoneClipboard(id())))))
                    .push_maybe(d.share.then(|| tip_button("document-send-symbolic", T.phone_send_files, Some(Message::PhoneSendFiles(id()))))),
            );
            for n in &d.notifications {
                let head = if n.title.is_empty() { n.app.clone() } else { format!("{} · {}", n.app, n.title) };
                column = column.push(
                    widget::Row::new()
                        .spacing(6)
                        .align_y(Alignment::Center)
                        .push(
                            widget::Column::new()
                                .push(text::caption(head).wrapping(iced::widget::text::Wrapping::None))
                                .push(text::body(n.text.as_str()).wrapping(iced::widget::text::Wrapping::None))
                                .width(Length::Fill)
                                .clip(true),
                        )
                        .push_maybe(n.dismissable.then(|| button::icon(icon::from_name("window-close-symbolic")).class(style::card_button()).padding(4).on_press(Message::PhoneDismiss(n.path.clone())))),
                );
            }
        }
        column.into()
    }

    /// The open to-dos, soonest first: ticked off with a click.
    pub(super) fn tasks_view(&self) -> Element<'_, Message> {
        let tasks = self.tasks.as_deref().unwrap_or_default();
        let mut column = widget::Column::new().spacing(8).push(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::from_name("checkbox-checked-symbolic").size(18))
                .push(container(text::heading(T.section_tasks).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                .push(text::caption(if tasks.is_empty() { String::new() } else { tasks.len().to_string() })),
        );
        if self.tasks.is_none() {
            return column
                .push(text::caption(T.no_calendar))
                .push(
                    widget::Row::new()
                        .align_y(Alignment::Center)
                        .push(widget::space().width(Length::Fill))
                        .push(button::text(T.add_accounts).class(style::card_button()).on_press(Message::Spawn("gnome-online-accounts-gtk", &[]))),
                )
                .into();
        }
        column = column.push(
            widget::text_input(T.add_task, self.task_input.as_str())
                .on_input(Message::TaskInput)
                .on_submit(|_| Message::AddTask),
        );
        if let Some(err) = &self.task_error {
            column = column.push(error_text(err));
        }
        if tasks.is_empty() {
            column = column.push(text::caption(T.no_tasks));
        }
        let today = self.now.date();
        for task in tasks.iter().take(8) {
            let mut label = widget::Column::new().push(text::body(task.summary.as_str()));
            if let Some(due) = task.due {
                let due_text = text::caption(i18n::short_date(due));
                label = label.push(if due < today { due_text.class(theme::Text::Accent) } else { due_text });
            }
            column = column.push(
                widget::Row::new()
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .push(widget::checkbox(false).on_toggle({
                        let uid = task.uid.clone();
                        move |_| Message::CompleteTask(uid.clone())
                    }))
                    .push(label.width(Length::Fill)),
            );
        }
        column.into()
    }

    /// The note; its "- [ ]" / "* [ ]" lines under it as boxes to tick.
    pub(super) fn note_view(&self) -> Element<'_, Message> {
        let head = self.card_head(named("accessories-text-editor-symbolic"), T.section_notes, None);
        let editor = iced::widget::text_editor(&self.note)
            .placeholder(T.note_placeholder)
            .height(Length::Fixed(120.0))
            .on_action(Message::Note);
        if self.note_checklist.is_empty() {
            return head.push(editor).into();
        }
        let (done_count, total_count) = self.note_counts;
        let mut summary = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(text::caption(format!("{done_count}/{total_count}")).width(Length::Fill));
        if done_count > 0 {
            summary = summary.push(button::text(T.clear_done).class(style::card_button()).on_press(Message::NoteClearDone));
        }
        self.note_checklist.iter().fold(head.push(editor).push(summary), |column, (line, done, what)| {
            let (line, done) = (*line, *done);
            let label = iced::widget::rich_text([iced::widget::span::<(), _>(what.as_str()).strikethrough(done)]).size(14);
            // Done ones fade back, struck through.
            let label = if done {
                label.class(theme::Text::Custom(|theme| iced::widget::text::Style {
                    color: Some(Color::from(theme.cosmic().background(false).on).scale_alpha(0.5)),
                    ..Default::default()
                }))
            } else {
                label
            };
            column.push(
                widget::Row::new()
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .push(widget::checkbox(done).on_toggle(move |_| Message::NoteCheck(line)))
                    .push(label.width(Length::Fill)),
            )
        })
        .into()
    }

    /// systemd's services: searched, or the pinned and failed ones; each
    /// with its state, its journal, and starting, stopping, restarting.
    pub(super) fn services_view(&self) -> Element<'_, Message> {
        let scope = if self.services_user { "user" } else { "system" };
        let mut column = widget::Column::new()
            .spacing(6)
            .push(
                widget::Row::new()
                    .spacing(4)
                    .align_y(Alignment::Center)
                    .push(icon::from_name("system-run-symbolic").size(18))
                    .push(container(text::heading(T.section_services).wrapping(iced::widget::text::Wrapping::None)).padding([0, 4]).width(Length::Fill).clip(true))
                    .push(choice(T.section_system, !self.services_user, Message::ServicesScope(false)))
                    .push(choice(T.user, self.services_user, Message::ServicesScope(true)))
                    .push(self.refresh_button("services", false, Message::ServicesScope(self.services_user))),
            )
            .push(widget::text_input(T.search_services, self.services_query.as_str()).on_input(Message::ServicesQuery));
        let Some(units) = &self.services else {
            return column.into();
        };
        let key = |u: &services::Unit| format!("{scope}:{}", u.name);
        let shown: Vec<&services::Unit> = if self.services_query.trim().is_empty() {
            // Pinned ones, and any that failed.
            units.iter().filter(|u| u.failed() || self.prefs.pinned_services.contains(&key(u))).collect()
        } else {
            services::search(units, &self.services_query).into_iter().take(15).collect()
        };
        if shown.is_empty() && self.services_query.trim().is_empty() {
            column = column.push(text::caption(T.services_hint));
        }
        if let Some(err) = &self.services_error {
            column = column.push(error_text(err));
        }
        for u in shown {
            let busy = self.services_busy.contains(&key(u));
            let pinned = self.prefs.pinned_services.contains(&key(u));
            let (running, failed) = (u.running(), u.failed());
            let about = if u.description.is_empty() { u.sub.clone() } else { format!("{} · {}", u.sub, u.description) };
            let (icon_name, tip, action) = start_stop(running);
            column = column.push(
                widget::Row::new()
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .push(state_dot(running, failed, self.pulse()))
                    .push(
                        widget::Column::new()
                            .push(text::body(u.short().to_string()).wrapping(iced::widget::text::Wrapping::None))
                            .push(text::caption(about).wrapping(iced::widget::text::Wrapping::None))
                            .width(Length::Fill)
                            .clip(true),
                    )
                    .push(tip_button(
                        if pinned { "starred-symbolic" } else { "non-starred-symbolic" },
                        if pinned { T.unpin } else { T.pin },
                        Some(Message::PinService(key(u))),
                    ))
                    .push(tip_button("text-x-generic-symbolic", T.logs, Some(Message::ServiceLogs(u.name.clone()))))
                    // The system's: stopping or restarting one asks first
                    // (the session may hang on it).
                    .push(self.guarded(
                        format!("stop:{}", key(u)),
                        icon_name,
                        tip,
                        (!busy).then(|| Message::ServiceAction(action, u.name.clone())),
                        running && !self.services_user,
                    ))
                    .push_maybe(running.then(|| {
                        let restart = (!busy).then(|| Message::ServiceAction("restart", u.name.clone()));
                        self.guarded(format!("restart:{}", key(u)), "system-reboot-symbolic", T.restart, restart, !self.services_user)
                    })),
            );
        }
        column.into()
    }

    /// Docker's Compose stacks, each opening to its containers: their state,
    /// their log, a shell in them.
    pub(super) fn docker_view(&self) -> Element<'_, Message> {
        let mut column = widget::Column::new().spacing(4).push(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::from_name("application-x-executable-symbolic").size(18))
                .push(text::heading("Docker").width(Length::Fill))
                .push(self.refresh_button("docker", false, Message::DockerRefresh)),
        );
        let Some(stacks) = &self.docker else {
            return column.push(text::caption(T.docker_unavailable)).into();
        };
        if stacks.is_empty() {
            column = column.push(text::caption(T.no_containers));
        }
        for stack in stacks {
            let open = self.docker_open.contains(&stack.name);
            let name = if stack.name.is_empty() { T.other_containers.to_string() } else { stack.name.clone() };
            let key = format!("stack:{}", stack.name);
            let busy = self.docker_busy.contains(&key);
            let mut row = widget::Row::new().spacing(2).align_y(Alignment::Center).push(
                button::custom(
                    widget::Row::new()
                        .spacing(8)
                        .align_y(Alignment::Center)
                        .push(state_dot(stack.running() > 0, false, self.pulse()))
                        .push(text::body(name).width(Length::Fill))
                        .push(text::caption(format!("{}/{}", stack.running(), stack.containers.len())))
                        .push(icon::from_name(if open { "go-up-symbolic" } else { "go-down-symbolic" }).size(16)),
                )
                .class(style::flat())
                .padding([6, 8])
                .width(Length::Fill)
                .on_press(Message::DockerStack(stack.name.clone())),
            );
            // A Compose stack as a whole: its folder, and start, stop, restart.
            if !stack.name.is_empty() {
                if let Some(folder) = &stack.folder {
                    row = row.push(tip_button("folder-open-symbolic", T.project_terminal, Some(Message::DockerFolder(folder.clone()))));
                }
                let (icon_name, tip, action) = start_stop(stack.running() > 0);
                let message = (!busy).then(|| Message::DockerStackAction(action, stack.name.clone()));
                // Stopping a whole stack asks first.
                row = row.push(self.guarded(format!("stop:{key}"), icon_name, tip, message, action == "stop"));
                // Restarting is for what runs.
                if stack.running() > 0 {
                    row = row.push(self.guarded(
                        format!("restart:{key}"),
                        "system-reboot-symbolic",
                        T.restart,
                        (!busy).then(|| Message::DockerStackAction("restart", stack.name.clone())),
                        true,
                    ));
                }
            }
            column = column.push(row);
            if !open {
                continue;
            }
            for c in &stack.containers {
                column = column.push(
                    widget::Row::new()
                        .spacing(8)
                        .padding([0, 8, 0, 24])
                        .align_y(Alignment::Center)
                        .push(state_dot(c.running, false, self.pulse()))
                        .push(
                            container(
                                widget::Column::new()
                                    .push(text::body(c.service.as_str()).wrapping(iced::widget::text::Wrapping::None))
                                    .push(text::caption(c.status.as_str()).wrapping(iced::widget::text::Wrapping::None)),
                            )
                            .width(Length::Fill)
                            .clip(true),
                        )
                        .push_maybe(c.web.as_ref().filter(|_| c.running).map(|url| tip_button("web-browser-symbolic", T.open_port, Some(Message::OpenUrl(url.clone())))))
                        .push(tip_button("text-x-generic-symbolic", T.logs, Some(Message::DockerLogs(c.id.clone()))))
                        .push(tip_button("utilities-terminal-symbolic", T.terminal, c.running.then(|| Message::DockerShell(c.id.clone()))))
                        .push({
                            let busy = self.docker_busy.contains(&c.id);
                            let (icon_name, tip, action) = start_stop(c.running);
                            tip_button(icon_name, tip, (!busy).then(|| Message::DockerContainer(action, c.id.clone())))
                        })
                        .push_maybe(c.running.then(|| {
                            tip_button("system-reboot-symbolic", T.restart, (!self.docker_busy.contains(&c.id)).then(|| Message::DockerContainer("restart", c.id.clone())))
                        })),
                );
            }
        }
        column.into()
    }

    /// Tailscale VPN: collapsible header (name, reload, connect toggle),
    /// expanding directly to the tailnet's clients (including this machine).
    pub(super) fn tailscale_view(&self) -> Element<'_, Message> {
        let shown = self.openness("tailscale", self.tailscale_open);
        let refresh = self.refresh_button("tailscale", false, Message::TailscaleRefresh);
        let Some(status) = &self.tailscale else {
            let head_row = widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::from_name("network-vpn-symbolic").size(18))
                .push(container(text::heading("Tailscale").wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                .push(refresh);
            let none = container(text::caption(T.tailscale_unavailable)).padding([0, 12, 12, 12]);
            return widget::Column::new().push(container(head_row).padding(12)).push(none).into();
        };
        let switch: Element<'_, Message> = widget::toggler(status.connected)
            .on_toggle_maybe((!self.tailscale_busy).then_some(Message::TailscaleToggle))
            .into();
        let head = self.collapsible_head(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::from_name("network-vpn-symbolic").size(18))
                .push(container(text::heading("Tailscale").wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                .push(self.chevron(shown))
                .into(),
            [refresh, container(switch).padding([0, 2, 0, 0]).into()],
            Message::TailscalePeersToggle,
        );
        // What there is to tell, folded or not: a login waiting, what went wrong.
        let login = status.auth_url.as_ref().map(|url| button::suggested(T.tailscale_login).on_press(Message::OpenUrl(url.clone())));
        let told = widget::Column::new().spacing(4).padding([0, 12]).push_maybe(login).push_maybe(self.tailscale_error.as_deref().map(error_text));
        let column = widget::Column::new().push(head).push(told);
        if shown <= 0.0 {
            return column.into();
        }
        let mut peers = widget::Column::new().spacing(4).padding([0, 12, 12, 12]);
        if status.peers.is_empty() {
            peers = peers.push(container(text::caption(T.tailscale_no_peers)).padding([2, 4]));
        }
        for peer in &status.peers {
            let exit = if peer.exit_node { T.tailscale_exit_node } else { "" };
            let detail = [peer.ip.as_str(), peer.os.as_str(), exit].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
            // A click copies its address (its name, without one).
            let copied = Some(if peer.ip.is_empty() { &peer.dns_name } else { &peer.ip }).filter(|value| !value.is_empty());
            let sign = copied.map(|value| icon::from_name(flourish::copy_icon(self.copied.as_ref(), value)).size(14).into());
            let line = flat_row(Some(state_dot(peer.online, false, self.pulse())), peer.name.clone(), Some(detail), sign, copied.map(|value| Message::Copy(value.clone())));
            let mut row = widget::Row::new().spacing(2).align_y(Alignment::Center).push(line);
            let reachable = !peer.is_self && status.connected && peer.online && !peer.ip.is_empty();
            if !peer.is_self && (peer.exit_node || (reachable && peer.exit_node_option)) {
                let (icon_name, tip, target) = if peer.exit_node {
                    ("process-stop-symbolic", T.tailscale_clear_exit_node, None)
                } else {
                    ("network-server-symbolic", T.tailscale_use_exit_node, Some(peer.ip.clone()))
                };
                row = row.push(tip_button(icon_name, tip, (!self.tailscale_busy).then(|| Message::TailscaleExitNode(target))));
            }
            if reachable {
                row = row.push(tip_button("utilities-terminal-symbolic", T.terminal, Some(Message::TailscaleSsh(peer.ip.clone()))));
            }
            peers = peers.push(row);
        }
        column.push(fold(peers.into(), shown, 56.0 * status.peers.len().max(1) as f32)).into()
    }

    /// The clipboard's history: a head that folds it, a search always there
    /// (typing unfolds), then the pinned and the latest entries, a click on
    /// one copying it; images side by side, `slots` to a row.
    pub(super) fn clipboard_view(&self, slots: usize) -> Element<'_, Message> {
        let per_row = slots.clamp(1, 5);
        let shown = self.openness("clipboard", self.clipboard_open || !self.clipboard_query.trim().is_empty());
        let count = self.clipboard_history.len();
        let clear = (self.clipboard_history.iter().any(|e| !e.pinned))
            .then(|| self.guarded_button("clipboard".into(), "edit-clear-all-symbolic", T.clipboard_clear, Some(Message::ClipboardClear), true, true));
        let head = self.collapsible_head(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::from_name("edit-paste-symbolic").size(18))
                .push(text::heading(T.section_clipboard))
                .push(text::caption(if count > 0 { count.to_string() } else { String::new() }).width(Length::Fill))
                .push(self.chevron(shown))
                .into(),
            clear,
            Message::ClipboardToggle,
        );
        let show_search = count > 0 || self.clipboard_open || !self.clipboard_query.is_empty();
        let search = show_search.then(|| container(widget::text_input(T.clipboard_search, &self.clipboard_query).on_input(Message::ClipboardQuery)).padding([0, 12, 12, 12]));
        if shown <= 0.0 {
            return widget::Column::new().push(head).push_maybe(search).into();
        }
        let actions = |entry: &crate::clipboard::Entry| {
            let (star, tip) = if entry.pinned { ("starred-symbolic", T.unpin) } else { ("non-starred-symbolic", T.pin) };
            [tip_button(star, tip, Some(Message::ClipboardPin(entry.id))), tip_button("edit-delete-symbolic", T.delete, Some(Message::ClipboardDelete(entry.id)))]
        };
        // ponytail: the first rows only, the search finds the rest; a list that scrolls, if more are wanted at once.
        let mut entries = crate::clipboard::visible(&self.clipboard_history, &self.clipboard_query).take(8.max(per_row * 3)).peekable();
        let mut list = widget::Column::new().spacing(6).padding([0, 12, 12, 12]);
        if entries.peek().is_none() {
            list = list.push(text::caption(if count == 0 { T.clipboard_empty } else { T.no_matches }));
        }
        while let Some(first) = entries.next() {
            if first.image.is_none() {
                let sign = icon::from_name(flourish::copy_icon(self.copied.as_ref(), &first.text)).size(14);
                let copy = flat_row(Some(sign.into()), crate::clipboard::one_line(&first.text, 56), None, None, Some(Message::Copy(first.text.clone())));
                list = list.push(widget::Row::new().spacing(2).align_y(Alignment::Center).push(copy).extend(actions(first)));
                continue;
            }
            // The images that follow one another, side by side.
            let mut images = vec![first];
            while images.len() < per_row
                && let Some(more) = entries.next_if(|e| e.image.is_some())
            {
                images.push(more);
            }
            let mut row = widget::Row::new().spacing(8).width(Length::Fill);
            for entry in &images {
                let file = entry.image.as_deref().unwrap_or_default();
                let thumb: Element<'_, Message> = match self.clipboard_thumbs.get(file).and_then(Option::as_ref) {
                    Some(handle) => iced::widget::image(handle.clone()).width(Length::Fill).height(Length::Fixed(86.0)).content_fit(iced::ContentFit::Contain).into(),
                    None => container(icon::from_name("image-x-generic-symbolic").size(28)).center_x(Length::Fill).center_y(Length::Fixed(86.0)).into(),
                };
                let foot = widget::Row::new()
                    .spacing(4)
                    .align_y(Alignment::Center)
                    .push(icon::from_name(flourish::copy_icon(self.copied.as_ref(), file)).size(12))
                    .push(container(text::caption(entry.size.map_or_else(|| entry.text.clone(), |(w, h)| format!("{w}×{h}"))).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                    .extend(actions(entry));
                let copy = button::custom(container(thumb).width(Length::Fill).clip(true).class(style::thumb_frame()))
                    .class(style::flat())
                    .padding(2)
                    .width(Length::Fill)
                    .on_press(Message::ClipboardCopyImage(file.to_string()));
                row = row.push(widget::Column::new().spacing(4).width(Length::Fill).push(copy).push(foot));
            }
            list = list.push(row.extend((images.len()..per_row).map(|_| widget::space().width(Length::Fill).into())));
        }
        widget::Column::new().push(head).push_maybe(search).push(fold(list.into(), shown, 500.0)).into()
    }

    /// A card's first line, in a column for the rest: its sign, its name,
    /// and the button that reads it again (its key, and what it sends).
    fn card_head(&self, sign: icon::Handle, name: &'static str, again: Option<(&str, Message)>) -> widget::Column<'static, Message, cosmic::Theme> {
        self.card_head_busy(sign, name, again.map(|(k, m)| (k, false, m)))
    }

    /// Unified card header: icon, clipped heading, and optional refresh button with accurate `busy` state.
    fn card_head_busy(
        &self,
        sign: icon::Handle,
        name: &'static str,
        again: Option<(&str, bool, Message)>,
    ) -> widget::Column<'static, Message, cosmic::Theme> {
        let head = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(icon::icon(sign).size(18))
            .push(container(text::heading(name).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
            .push_maybe(again.map(|(key, busy, message)| self.refresh_button(key, busy, message)));
        widget::Column::new().spacing(6).push(head)
    }

    /// Local Git repositories: branch, dirty/untracked/ahead/behind, open terminal/folder.
    pub(super) fn git_view(&self) -> Element<'_, Message> {
        let mut column = self.card_head(icons::git(), T.section_git, Some(("git", Message::GitRefresh)));
        if self.git_repos.is_empty() {
            return column.push(text::caption(T.git_empty)).push(card_settings_cta(Section::Git)).into();
        }
        // ponytail: the first ten, most lately changed first; a list that scrolls, if someone has more to watch.
        for repo in self.git_repos.iter().take(10) {
            // "main · ±3 · ?1 · ↑2": only what there is of each.
            let count = |sign: char, n: usize| (n > 0).then(|| format!("{sign}{n}"));
            let state = repo.is_clean().then(|| T.git_clean.to_string());
            let parts = [Some(repo.branch.clone()), state, count('±', repo.dirty), count('?', repo.untracked), count('↑', repo.ahead), count('↓', repo.behind)];
            let detail = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let line = flat_row(Some(state_dot(repo.is_clean(), !repo.is_clean(), self.pulse())), repo.name.clone(), Some(detail), None, Some(Message::GitOpenTerminal(repo.path.clone())));
            let folder = tip_button("folder-open-symbolic", T.open_folder, Some(Message::OpenPath(repo.path.clone())));
            column = column.push(widget::Row::new().spacing(2).align_y(Alignment::Center).push(line).push(folder));
        }
        column.into()
    }

    /// Server & endpoint uptime/ping monitor.
    pub(super) fn uptime_view(&self) -> Element<'_, Message> {
        let mut column = self.card_head(
            icon::from_name("network-server-symbolic").handle(),
            T.section_uptime,
            Some(("uptime", Message::UptimeRefresh)),
        );
        // Nothing to ask after, or not answered yet.
        if self.uptime_statuses.is_empty() {
            if self.prefs.uptime_endpoints.is_empty() {
                return column.push(text::caption(T.uptime_empty)).push(card_settings_cta(Section::Uptime)).into();
            }
            return column.push(text::caption("…")).into();
        }
        for ep in &self.uptime_statuses {
            // A web address opens; a host pinged only tells.
            let open = (ep.target.starts_with("http://") || ep.target.starts_with("https://")).then(|| Message::OpenUrl(ep.target.clone()));
            let detail = text::caption(ep.detail.as_str()).into();
            column = column.push(flat_row(Some(state_dot(ep.up, !ep.up, self.pulse())), ep.name.clone(), None, Some(detail), open));
        }
        column.into()
    }

    /// Local backup & snapshot status (Timeshift, Snapper, systemd timers, custom).
    pub(super) fn backups_view(&self) -> Element<'_, Message> {
        let mut column = self.card_head(
            named("drive-harddisk-system-symbolic"),
            T.section_backups,
            Some(("backups", Message::BackupsRefresh)),
        );
        if self.backups.is_empty() {
            return column.push(text::caption(T.backups_empty)).push(card_settings_cta(Section::Backups)).into();
        }
        for src in &self.backups {
            let stale = src.is_stale(self.prefs.backup_warn_days);
            let tool = text::caption(src.tool.as_str()).into();
            column = column.push(flat_row(Some(state_dot(!stale, stale, self.pulse())), src.label.clone(), Some(src.detail.clone()), Some(tool), None));
        }
        column.into()
    }

    /// Offline recent user files from built-in XDG home folders & recently-used.xbel:
    /// collapsible header, rendered either as a `1..=5` thumbnail tile grid or compact rows.
    pub(super) fn recent_files_view(&self, slots: usize) -> Element<'_, Message> {
        let count = self.recent_files.len();
        let shown = self.openness("recent_files", self.prefs.recent_files_open);
        let refresh = self.refresh_button("recent_files", self.recent_files_scanning, Message::RecentFilesRefresh);
        let head = self.collapsible_head(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::icon(named("document-open-recent-symbolic")).size(18))
                .push(
                    container(text::heading(T.section_recent_files).wrapping(iced::widget::text::Wrapping::None))
                        .width(Length::Fill)
                        .clip(true),
                )
                .push_maybe((count > 0).then(|| text::caption(count.to_string())))
                .push(self.chevron(shown))
                .into(),
            [refresh],
            Message::RecentFilesToggle,
        );
        if shown <= 0.0 {
            return head;
        }
        let is_grid = self.prefs.recent_files.view == crate::recent_files::RecentFilesView::Grid;
        let per_row = slots.clamp(1, 5);
        let mut body = widget::Column::new()
            .spacing(if is_grid { 8 } else { 4 })
            .padding([0, 12, 12, 12]);
        let fold_height = if self.recent_files.is_empty() {
            body = body.push(text::caption(T.recent_files_empty)).push(card_settings_cta(Section::RecentFiles));
            140.0
        } else {
            let now_sec = jiff::Timestamp::now().as_second();
            let detail_for = |item: &crate::recent_files::RecentFile| {
                let age = crate::recent_files::format_age(item.timestamp, now_sec);
                match (item.folder.is_empty(), age.is_empty()) {
                    (false, false) => format!("{} · {age}", item.folder),
                    (false, true) => item.folder.clone(),
                    (true, false) => age,
                    (true, true) => String::new(),
                }
            };
            if is_grid {
                for group in self.recent_files.chunks(per_row) {
                    let mut row = widget::Row::new().spacing(8).width(Length::Fill);
                    for item in group {
                        let thumb: Element<'_, Message> = match self
                            .recent_file_thumbs
                            .get(item.path.as_str())
                            .filter(|(ts, _)| *ts == item.timestamp)
                            .and_then(|(_, handle)| handle.as_ref())
                        {
                            Some(handle) => iced::widget::image(handle.clone())
                                .width(Length::Fill)
                                .height(Length::Fixed(86.0))
                                .content_fit(iced::ContentFit::Contain)
                                .into(),
                            None => container(icon::icon(named(item.icon)).size(32))
                                .center_x(Length::Fill)
                                .center_y(Length::Fixed(86.0))
                                .into(),
                        };
                        let framed = container(thumb).width(Length::Fill).clip(true).class(style::thumb_frame());
                        let name = container(
                            text::caption(crate::clipboard::one_line(&item.name, 48))
                                .wrapping(iced::widget::text::Wrapping::None),
                        )
                        .width(Length::Fill)
                        .clip(true);
                        let tile = button::custom(widget::Column::new().spacing(6).push(framed).push(name))
                            .padding(6)
                            .width(Length::Fill)
                            .class(style::window_tile(false))
                            .on_press(Message::RecentFileOpen(item.path.clone()));
                        let detail = detail_for(item);
                        let foot = widget::Row::new()
                            .spacing(4)
                            .align_y(Alignment::Center)
                            .push(
                                container(text::caption(detail).wrapping(iced::widget::text::Wrapping::None))
                                    .width(Length::Fill)
                                    .clip(true),
                            )
                            .push(tip_button(
                                "folder-open-symbolic",
                                T.open_folder,
                                Some(Message::RecentFileFolder(item.path.clone())),
                            ));
                        row = row.push(widget::Column::new().spacing(4).width(Length::Fill).push(tile).push(foot));
                    }
                    body = body.push(row.extend((group.len()..per_row).map(|_| widget::space().width(Length::Fill).into())));
                }
                (count.div_ceil(per_row).max(1) as f32 * 160.0).max(200.0)
            } else {
                for item in &self.recent_files {
                    let detail = detail_for(item);
                    let lead = icon::icon(named(item.icon)).size(16).into();
                    let line = flat_row(
                        Some(lead),
                        item.name.clone(),
                        (!detail.is_empty()).then_some(detail),
                        None,
                        Some(Message::RecentFileOpen(item.path.clone())),
                    );
                    let folder = tip_button("folder-open-symbolic", T.open_folder, Some(Message::RecentFileFolder(item.path.clone())));
                    body = body.push(widget::Row::new().spacing(2).align_y(Alignment::Center).push(line).push(folder));
                }
                (count.max(1) as f32 * 52.0).max(160.0)
            }
        };
        widget::Column::new().push(head).push(fold(body.into(), shown, fold_height)).into()
    }

    /// Local Home Assistant entities (lights, switches, scenes, sensors).
    pub(super) fn homeassistant_view(&self) -> Element<'_, Message> {
        let mut column = self.card_head(
            icon::from_name("go-home-symbolic").handle(),
            T.section_homeassistant,
            Some(("ha", Message::HaRefresh)),
        );
        // (A preview has entities without either: made-up ones.)
        if self.ha_entities.is_empty() && (self.prefs.ha_url.is_empty() || self.prefs.ha_token.is_empty()) {
            return column.push(text::caption(T.ha_unconfigured)).push(card_settings_cta(Section::HomeAssistant)).into();
        }
        if let Some(err) = &self.ha_error {
            column = column.push(error_text(err.as_str()));
        }
        for entity in &self.ha_entities {
            let id = entity.entity_id.clone();
            let control: Element<'_, Message> = if matches!(entity.domain.as_str(), "scene" | "script") {
                tip_button("media-playback-start-symbolic", T.start, Some(Message::HaToggle(id)))
            } else if entity.is_toggleable() {
                widget::toggler(entity.is_on()).on_toggle(move |_| Message::HaToggle(id.clone())).into()
            } else {
                text::body(entity.display_state()).into()
            };
            column = column.push(flat_row(None, entity.name.clone(), Some(entity.entity_id.clone()), Some(control), None));
        }
        column.into()
    }

    /// Daily habit tracker: checkable routines, streak count, 7-day dot strip.
    pub(super) fn habits_view(&self) -> Element<'_, Message> {
        let today = self.now.date();
        let mut column = self.card_head(icon::from_name("emblem-ok-symbolic").handle(), T.section_habits, None);
        if self.habits.is_empty() {
            column = column.push(text::caption(T.habits_empty));
        } else {
            for habit in &self.habits {
                let done = crate::habits::is_done_on(habit, today);
                let streak = crate::habits::streak(habit, today);
                let week = crate::habits::last_7_days(habit, today);
                let dots = widget::Row::with_children(week.map(|day_done| state_dot(day_done, false, None))).spacing(3).align_y(Alignment::Center);
                let check = icon::from_name(if done { "checkbox-checked-symbolic" } else { "checkbox-symbolic" }).size(16);
                let days = (streak > 0).then(|| i18n::using("habits-streak", &[streak.to_string()]));
                let line = flat_row(Some(check.into()), habit.name.clone(), days, Some(dots.into()), Some(Message::HabitToggle(habit.id)));
                // Its days go with it: asked first.
                let delete = self.guarded(format!("habit:{}", habit.id), "edit-delete-symbolic", T.delete, Some(Message::HabitDelete(habit.id)), true);
                column = column.push(widget::Row::new().spacing(2).align_y(Alignment::Center).push(line).push(delete));
            }
        }
        let add_row = widget::Row::new()
            .spacing(6)
            .align_y(Alignment::Center)
            .push(
                widget::text_input(T.habits_add_placeholder, &self.habit_input)
                    .on_input(Message::HabitInput)
                    .on_submit(|_| Message::HabitAdd),
            )
            .push(tip_button("list-add-symbolic", T.add, Some(Message::HabitAdd)));
        column.push(add_row).into()
    }

    /// The open windows, `slots` (1 to 5) to a row: each its picture (its
    /// app's icon until there is one), its name, a click bringing it up,
    /// and a button in its corner that closes it.
    pub(super) fn windows_view(&self, slots: usize) -> Element<'_, Message> {
        let per_row = slots.clamp(1, 5);
        let mut column = self.card_head(named("focus-windows-symbolic"), T.section_windows, Some(("windows", Message::WindowsCapture))).spacing(8);
        if self.open_windows.is_empty() {
            return column.push(text::caption(T.windows_empty)).into();
        }
        for group in self.open_windows.chunks(per_row) {
            let mut row = widget::Row::new().spacing(8).width(Length::Fill);
            for win in group {
                let app_icon = self.app_icon_for(&win.app_id).unwrap_or("application-x-executable-symbolic");
                let icon_handle = icons::app_icon(app_icon);
                let thumb: Element<'_, Message> = match self.window_thumbs.get(&win.id) {
                    Some(handle) => iced::widget::image(handle.clone()).width(Length::Fill).height(Length::Fixed(92.0)).content_fit(iced::ContentFit::Contain).into(),
                    None => container(icon::icon(icon_handle.clone()).size(32)).center_x(Length::Fill).center_y(Length::Fixed(92.0)).into(),
                };
                let name = widget::Row::new()
                    .spacing(6)
                    .align_y(Alignment::Center)
                    .push(icon::icon(icon_handle).size(14))
                    .push(container(text::caption(crate::clipboard::one_line(&win.title, 48)).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true));
                let framed = container(thumb).width(Length::Fill).clip(true).class(style::thumb_frame());
                let tile = button::custom(widget::Column::new().spacing(6).push(framed).push(name))
                    .padding(6)
                    .width(Length::Fill)
                    .class(style::window_tile(win.active))
                    .on_press(Message::WindowActivate(win.id.clone()));
                // The window is asked to close, as by its own button: an app with something unsaved asks back.
                let close = button::custom(icon::from_name("window-close-symbolic").size(12))
                    .padding(5)
                    .class(theme::Button::Destructive)
                    .on_press(Message::WindowClose(win.id.clone()));
                let corner = container(widget::tooltip(close, text::caption(T.close), widget::tooltip::Position::Left)).width(Length::Fill).align_x(Alignment::End).padding([4, 4, 0, 0]);
                row = row.push(iced::widget::stack![tile, corner].width(Length::Fill));
            }
            column = column.push(row.extend((group.len()..per_row).map(|_| widget::space().width(Length::Fill).into())));
        }
        column.into()
    }

    /// Other places' time, then timers: started with a click, counted down.
    pub(super) fn clocks_view(&self) -> Element<'_, Message> {
        let mut column = self
            .card_head(named("preferences-system-time-symbolic"), T.section_clocks, None)
            .spacing(8);
        let dial = |at: &jiff::ZonedDateTime| {
            iced::widget::canvas(sky::Kept(sky::Dial { hour: at.hour() as f32, minute: at.minute() as f32, second: at.second() as f32 }))
                .width(Length::Fixed(30.0))
                .height(Length::Fixed(30.0))
        };
        // Here first: where the zone says (a preview's made up, as its
        // weather), and today's date in full.
        let city = |zone: &str| zone.rsplit('/').next().unwrap_or(zone).replace('_', " ");
        let here = if super::private() {
            "Vienna".to_string()
        } else {
            self.now.time_zone().iana_name().map_or_else(|| self.now.strftime("%Z").to_string(), city)
        };
        column = column.push(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(dial(&self.now))
                .push(
                    widget::Column::new()
                        .push(text::body(here))
                        .push(text::caption(i18n::long_date(self.now.date())))
                        .width(Length::Fill),
                )
                .push(text::title4(i18n::clock(self.now.time()))),
        );
        let here = self.now.offset().seconds();
        for zone in &self.prefs.clocks {
            let Some(tz) = cached_timezone(zone) else { continue };
            let there = self.now.with_time_zone(tz);
            let city = city(zone);
            let apart = there.offset().seconds() - here;
            let mut note = match (apart / 3600, (apart % 3600).abs() / 60) {
                (h, 0) => format!("{h:+} h"),
                (h, m) => format!("{}{}:{m:02}", if apart < 0 { "-" } else { "+" }, h.abs()),
            };
            if there.date() != self.now.date() {
                note = format!("{} · {note}", i18n::weekday_short(there.date()));
            }
            column = column.push(
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(dial(&there))
                    .push(widget::Column::new().push(text::body(city)).push(text::caption(note)).width(Length::Fill))
                    .push(text::title4(i18n::clock(there.time()))),
            );
        }
        column = column.push(widget::divider::horizontal::light());
        let preset_btns: Vec<Element<'_, Message>> = [5u64, 10, 15, 30]
            .into_iter()
            .map(|minutes| {
                button::text(format!("{minutes} min"))
                    .class(style::card_button())
                    .on_press(Message::StartTimer(Duration::from_secs(minutes * 60), String::new()))
                    .into()
            })
            .collect();
        let presets = widget::flex_row(preset_btns).row_spacing(4).column_spacing(4);
        // Any other length, in minutes, maybe with a name: "10 pasta".
        let start = crate::alarms::timer(&self.timer_input).map(|(length, name)| Message::StartTimer(length, name));
        let custom = widget::Row::new()
            .spacing(8)
            .align_y(Alignment::Center)
            .push(
                widget::text_input(T.timer_hint, self.timer_input.as_str())
                    .on_input(Message::TimerInput)
                    .on_submit_maybe(start.clone().map(|m| move |_| m.clone()))
                    .width(Length::Fill),
            )
            .push(button::icon(icon::from_name("media-playback-start-symbolic")).class(style::card_button()).padding(6).on_press_maybe(start));
        column = column.push(presets).push(custom);
        let now = Instant::now();
        for (ends, length, name) in &self.timers {
            let left = ends.saturating_duration_since(now);
            column = column.push(
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(text::body(pomodoro::clock(left)))
                    .push_maybe((!name.is_empty()).then(|| {
                        container(text::body(name.clone()).wrapping(iced::widget::text::Wrapping::None))
                            .max_width(110.0)
                            .clip(true)
                    }))
                    .push(widget::determinate_linear(1.0 - left.as_secs_f32() / length.as_secs_f32().max(1.0)).width(Length::Fill))
                    .push(button::icon(icon::from_name("window-close-symbolic")).class(style::card_button()).padding(4).on_press(Message::StopTimer(*ends))),
            );
        }
        column = column.push(widget::divider::horizontal::light());
        // Alarms at a time of day: "7:30 wake up".
        let add = crate::alarms::alarm(&self.alarm_input).is_some().then_some(Message::AddAlarm);
        column = column.push(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::from_name("alarm-symbolic").size(18))
                .push(
                    widget::text_input(T.alarm_hint, self.alarm_input.as_str())
                        .on_input(Message::AlarmInput)
                        .on_submit_maybe(add.clone().map(|m| move |_| m.clone()))
                        .width(Length::Fill),
                )
                .push(button::icon(icon::from_name("list-add-symbolic")).class(style::card_button()).padding(6).on_press_maybe(add)),
        );
        for a in &self.alarms {
            let (repeat_label, repeat_on) = if a.weekdays {
                (T.weekdays, true)
            } else {
                (T.every_day, a.daily)
            };
            column = column.push(
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(icon::from_name("alarm-symbolic").size(16))
                    .push(text::body(i18n::clock(a.time())))
                    .push(container(text::body(a.name.clone()).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                    .push(choice(repeat_label, repeat_on, Message::AlarmRepeat(a.id)))
                    .push(button::icon(icon::from_name("window-close-symbolic")).class(style::card_button()).padding(4).on_press(Message::RemoveAlarm(a.id))),
            );
        }
        column.into()
    }

    /// Each app's volume, folded away unless opened (remembered).
    pub(super) fn mixer(&self) -> Element<'_, Message> {
        let shown = self.openness("mixer", self.prefs.mixer_open);
        let head = button::custom(
            widget::Row::new()
                .align_y(Alignment::Center)
                .push(text::body(T.applications).font(cosmic::font::bold()).width(Length::Fill))
                .push(self.chevron(shown)),
        )
        .class(style::flat())
        .padding([6, 4])
        .width(Length::Fill)
        .on_press(Message::ToggleMixer);
        let column = widget::Column::new().spacing(6).push(head);
        if shown <= 0.0 {
            return column.into();
        }
        column.push(fold(self.streams(), shown, 300.0)).into()
    }

    /// Each playing app with its volume.
    pub(super) fn streams(&self) -> Element<'_, Message> {
        let mut column = widget::Column::new().spacing(6);
        if self.audio.streams.is_empty() {
            column = column.push(container(text::caption(T.no_apps_playing)).padding([0, 4]));
        }
        for stream in &self.audio.streams {
            let level = match self.stream_drag {
                Some((index, level)) if index == stream.index => level,
                _ => stream.volume,
            };
            let mute = if stream.muted { "audio-volume-muted-symbolic" } else { "audio-volume-high-symbolic" };
            let index = stream.index;
            column = column.push(
                widget::Column::new()
                    .spacing(2)
                    .push(
                        widget::Row::new()
                            .spacing(8)
                            .align_y(Alignment::Center)
                            .push(icon::from_name(stream.icon.as_str()).size(16))
                            .push(container(text::caption(stream.app.as_str()).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true)),
                    )
                    .push(
                        widget::Row::new()
                            .spacing(8)
                            .align_y(Alignment::Center)
                            .push(button::icon(icon::from_name(mute)).class(style::card_button()).padding(4).on_press(Message::StreamMute(index)))
                            .push(wheeled(
                                widget::slider(0.0..=1.0, level, move |v| Message::StreamVolume(index, v))
                                    .step(0.01_f32)
                                    .on_release(Message::StreamRelease)
                                    .into(),
                                level,
                                0.0,
                                0.05,
                                move |v| Message::StreamVolume(index, v),
                            ))
                            .push(percent(level)),
                    ),
            );
        }
        column.into()
    }

    /// The AI coding assistants signed in to: each window's share used, a
    /// bar, and when it starts over.
    pub(super) fn usage_view(&self) -> Element<'_, Message> {
        let mut column = self.card_head_busy(
            icons::meter(60.0, 30.0),
            T.section_usage,
            Some(("usage", self.usage_reading, Message::UsageRefresh)),
        );
        let shown: Vec<&usage::Provider> = self.usage_shown().collect();
        if shown.is_empty() && self.usage_at.is_some() {
            column = column.push(text::caption(T.usage_none)).push(
                widget::Row::new()
                    .align_y(Alignment::Center)
                    .push(widget::space().width(Length::Fill))
                    .push(button::text(T.card_settings).class(style::card_button()).on_press(Message::OpenSettings(Some("usage")))),
            );
        }
        let (grow, now) = (self.intro(), jiff::Timestamp::now());
        for (i, p) in shown.into_iter().enumerate() {
            // Each assistant under a dot of its own color.
            let color = match p.name {
                "Claude" => Color::from_rgb8(0xD9, 0x77, 0x57),
                "Codex" => Color::from_rgb8(0x10, 0xA3, 0x7F),
                _ => Color::from_rgb8(0x42, 0x85, 0xF4),
            };
            let dot = container(widget::space()).width(Length::Fixed(8.0)).height(Length::Fixed(8.0)).class(theme::Container::custom(move |_| {
                container::Style { background: Some(color.into()), border: iced::Border { radius: 4.0.into(), ..Default::default() }, ..Default::default() }
            }));
            column = column.push(
                container(widget::Row::new().spacing(8).align_y(Alignment::Center).push(dot).push(text::body(p.name).font(cosmic::font::bold())))
                    .padding([if i > 0 { 6 } else { 0 }, 0, 0, 0]),
            );
            // Two windows to a line, so set (the session beside the week);
            // one left over (a model's) across the card.
            for pair in p.limits.chunks(if self.prefs.usage_pairs { 2 } else { 1 }) {
                column = column.push(widget::Row::with_children(pair.iter().map(|limit| self.limit_view(limit, grow, now))).spacing(14));
            }
            // Its last 24 hours, the newest on the right: what was used,
            // or as the bars, what was left.
            if let Some(levels) = self.usage_curve(p.name) {
                let values = levels.iter().map(|used| if self.prefs.usage_left { 1.0 - used } else { *used }).collect();
                column = column.push(iced::widget::canvas(sky::Kept(sky::Curve { values, grow })).width(Length::Fill).height(Length::Fixed(28.0)));
            }
        }
        column.into()
    }

    /// One window: its name and when it starts over, then its bar with
    /// the share beside it.
    fn limit_view(&self, limit: &usage::Limit, grow: f32, now: jiff::Timestamp) -> Element<'_, Message> {
        let left = self.prefs.usage_left;
        let used = limit.percent / 100.0;
        // Used: filling up as the popup opens; left: running down.
        let fill = if left { 1.0 - used * grow } else { used * grow };
        let pace = limit.gone(now).filter(|_| self.prefs.usage_pace).map(|gone| if left { 1.0 - gone } else { gone });
        // Near the limit: in its bar's color.
        let mut share = text::body(format!("{:.0}%", fill * 100.0)).font(cosmic::font::bold());
        if used >= 0.9 {
            share = share.class(theme::Text::Custom(|theme| iced::widget::text::Style { color: Some(theme.cosmic().destructive_color().into()), ..Default::default() }));
        } else if used >= 0.75 {
            share = share.class(theme::Text::Custom(|theme| iced::widget::text::Style { color: Some(theme.cosmic().warning_color().into()), ..Default::default() }));
        }
        let faint = theme::Text::Custom(|theme| iced::widget::text::Style {
            color: Some(Color::from(theme.cosmic().on_bg_color()).scale_alpha(0.6)),
            ..Default::default()
        });
        // Running out before it starts over: when, in place of that time.
        let when = match self.runs_out(limit, now) {
            Some(out) => text::caption(out).class(theme::Text::Custom(|theme| iced::widget::text::Style { color: Some(theme.cosmic().warning_color().into()), ..Default::default() })),
            None => text::caption(self.resets(limit).trim_start().to_string()).class(faint),
        };
        widget::Column::new()
            .width(Length::Fill)
            .push(
                widget::Row::new()
                    .spacing(6)
                    .align_y(Alignment::Center)
                    // Half the card wide, a long name gives way to the time.
                    .push(container(text::caption(window_name(&limit.window)).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true))
                    .push(when.wrapping(iced::widget::text::Wrapping::None)),
            )
            .push(
                widget::Row::new()
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .push(
                        iced::widget::canvas(sky::Kept(sky::Meter {
                            fill,
                            level: used,
                            pace,
                            t: self.moving().filter(|t| (0.6..1.7).contains(t)),
                        }))
                        .width(Length::Fill)
                        .height(Length::Fixed(sky::Meter::HEIGHT)),
                    )
                    .push(container(share).align_right(Length::Fixed(40.0))),
            )
            .into()
    }

    /// A script card of the user's: what its command printed, as text,
    /// a bar, rows and buttons. None for one no longer there.
    pub(super) fn script_view(&self, id: u32) -> Option<Element<'_, Message>> {
        let card = self.prefs.scripts.iter().find(|c| c.id == id)?;
        let state = self.scripts.get(&id);
        let out = state.and_then(|s| s.out.as_ref());
        let ok = out.and_then(|o| o.as_ref().ok());
        let icon_name = ok.and_then(|o| o.icon.clone()).unwrap_or_else(|| "utilities-terminal-symbolic".into());
        let title = ok.and_then(|o| o.title.clone()).unwrap_or_else(|| card.name.clone());
        let tone_dot = ok.and_then(|o| o.tone).map(|tone| {
            container(widget::space())
                .width(Length::Fixed(8.0))
                .height(Length::Fixed(8.0))
                .class(theme::Container::custom(move |theme| {
                    let cosmic = theme.cosmic();
                    let color: Color = match tone {
                        script::Tone::Ok => cosmic.success_color().into(),
                        script::Tone::Warn => cosmic.warning_color().into(),
                        script::Tone::Error => cosmic.destructive_color().into(),
                    };
                    container::Style {
                        background: Some(color.into()),
                        border: iced::Border { radius: 4.0.into(), ..Default::default() },
                        ..Default::default()
                    }
                }))
        });
        let mut column = widget::Column::new().spacing(6).push(
            widget::Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .push(icon::from_name(icon_name).size(18))
                .push(text::heading(title).width(Length::Fill))
                .push_maybe(tone_dot)
                .push(self.refresh_button("script", state.is_some_and(|s| s.busy), Message::ScriptRun(id))),
        );
        match out {
            None => {}
            // A silent failure: said so.
            Some(Err(err)) => column = column.push(error_text(if err.is_empty() { T.script_failed } else { err })),
            Some(Ok(o)) => {
                if let Some(t) = &o.text {
                    column = column.push(text::body(t.clone()));
                }
                if let Some(p) = o.progress {
                    column = column.push(widget::determinate_linear(p * self.intro()).width(Length::Fill));
                }
                for line in &o.lines {
                    let row = widget::Row::new()
                        .spacing(8)
                        .align_y(Alignment::Center)
                        .push_maybe(line.icon.as_ref().map(|i| icon::from_name(i.clone()).size(16)))
                        .push(
                            widget::Column::new()
                                .push(text::body(line.text.clone()))
                                .push_maybe(line.detail.as_ref().map(|d| text::caption(d.clone())))
                                .width(Length::Fill),
                        )
                        .push_maybe(
                            line.command.is_none().then_some(line.copy.as_ref()).flatten().map(|val| {
                                icon::from_name(flourish::copy_icon(self.copied.as_ref(), val)).size(14)
                            }),
                        );
                    column = column.push(match (&line.command, &line.copy) {
                        (Some(command), _) => ran(
                            button::custom(row)
                                .class(style::flat())
                                .padding([4, 8])
                                .width(Length::Fill)
                                .on_press(Message::ScriptCommand(id, command.clone()))
                                .into(),
                            command,
                        ),
                        (None, Some(val)) => button::custom(row)
                            .class(style::flat())
                            .padding([4, 8])
                            .width(Length::Fill)
                            .on_press(Message::Copy(val.clone()))
                            .into(),
                        (None, None) => container(row).padding([4, 8]).into(),
                    });
                }
                if !o.actions.is_empty() {
                    let buttons = o.actions.iter().map(|a| {
                        let mut b = button::standard(a.label.clone());
                        if let Some(i) = &a.icon {
                            b = b.leading_icon(icon::from_name(i.clone()));
                        }
                        ran(b.on_press(Message::ScriptCommand(id, a.command.clone())).into(), &a.command)
                    });
                    column = column.push(widget::flex_row(buttons.collect()).spacing(6));
                }
            }
        }
        Some(column.into())
    }
}

/// What a script card's row or button runs, on hover: it comes from the
/// script's output, which may pass on text from elsewhere.
fn ran<'a>(button: Element<'a, Message>, command: &str) -> Element<'a, Message> {
    widget::tooltip(button, text::caption(command.to_string()), widget::tooltip::Position::Top).into()
}

/// Right-aligned "Card settings" button shown in empty/unconfigured card states.
fn card_settings_cta(section: Section) -> Element<'static, Message> {
    widget::Row::new()
        .align_y(Alignment::Center)
        .push(widget::space().width(Length::Fill))
        .push(button::text(T.card_settings).class(style::card_button()).on_press(Message::OpenCardSettings(Some(section))))
        .into()
}

/// An icon button with its name on hover; greyed out without a message.
/// A line of a list: what leads it, its name with a caption under it, what
/// ends it. A click on it sends `message`; with none, it only tells.
fn flat_row<'a>(lead: Option<Element<'a, Message>>, title: String, caption: Option<String>, tail: Option<Element<'a, Message>>, message: Option<Message>) -> Element<'a, Message> {
    let whole = iced::widget::text::Wrapping::None;
    let words = container(
        widget::Column::new()
            .push(text::body(title).wrapping(whole))
            .push_maybe(caption.map(|caption| text::caption(caption).wrapping(whole))),
    )
    .width(Length::Fill)
    .clip(true);
    let line = widget::Row::new().spacing(8).align_y(Alignment::Center).push_maybe(lead).push(words).push_maybe(tail);
    match message {
        Some(message) => button::custom(line).class(style::flat()).padding([4, 8]).width(Length::Fill).on_press(message).into(),
        None => container(line).padding([4, 8]).width(Length::Fill).into(),
    }
}

pub(super) fn tip_button(icon_name: &'static str, tip: &'static str, message: Option<Message>) -> Element<'static, Message> {
    widget::tooltip(
        button::icon(icon::from_name(icon_name)).class(style::card_button()).padding(4).on_press_maybe(message),
        text::caption(tip),
        widget::tooltip::Position::Left,
    )
    .into()
}

fn header_tip_button(icon_name: &'static str, tip: impl Into<String>, message: Option<Message>) -> Element<'static, Message> {
    widget::tooltip(
        button::icon(icon::from_name(icon_name))
            .class(style::card_button())
            .padding(6)
            .on_press_maybe(message),
        text::caption(tip.into()),
        widget::tooltip::Position::Left,
    )
    .into()
}

/// The icon, name and action that start or (running) stop something.
fn start_stop(running: bool) -> (&'static str, &'static str, &'static str) {
    if running { ("media-playback-stop-symbolic", T.stop, "stop") } else { ("media-playback-start-symbolic", T.start, "start") }
}

/// A small dot: red failed, green running (glowing with the beat while the
/// cards move), faint stopped.
fn state_dot(running: bool, failed: bool, pulse: Option<f32>) -> Element<'static, Message> {
    container(widget::space())
        .width(Length::Fixed(8.0))
        .height(Length::Fixed(8.0))
        .class(theme::Container::custom(move |theme| {
            let cosmic = theme.cosmic();
            let color: Color = if failed {
                cosmic.destructive_color().into()
            } else if running {
                cosmic.success_color().into()
            } else {
                Color::from(cosmic.button.on).scale_alpha(0.3)
            };
            container::Style {
                background: Some(color.into()),
                border: iced::Border { radius: 4.0.into(), ..Default::default() },
                shadow: match pulse.filter(|_| running && !failed) {
                    Some(p) => iced::Shadow { color: color.scale_alpha(0.3 + 0.5 * p), offset: iced::Vector::ZERO, blur_radius: 2.0 + 5.0 * p },
                    None => iced::Shadow::default(),
                },
                ..Default::default()
            }
        }))
        .into()
}

/// An hour's figure for `measure` over `hours`: rain chances combined, amounts
/// summed, the strongest wind and sun, the mean humidity.
fn figure(measure: Measure, hours: &[weather::Hour]) -> f64 {
    let all = hours.iter();
    match measure {
        Measure::Chance => 100.0 * (1.0 - all.map(|h| 1.0 - h.chance as f64 / 100.0).product::<f64>()),
        Measure::Amount => all.map(|h| h.precipitation).sum(),
        Measure::Wind => all.map(|h| h.wind).fold(0.0, f64::max),
        Measure::Uv => all.map(|h| h.uv).fold(0.0, f64::max),
        Measure::Humidity => all.map(|h| h.humidity as f64).sum::<f64>() / hours.len().max(1) as f64,
        Measure::Off | Measure::Temperature => 0.0,
    }
}

/// A figure written out, or nothing when there's no rain to speak of.
fn written(measure: Measure, value: f64, w: &Weather) -> String {
    match measure {
        Measure::Chance if value.round() < 1.0 => String::new(),
        Measure::Amount if value < 0.05 => String::new(),
        _ => written_always(measure, value, w),
    }
}

fn written_always(measure: Measure, value: f64, w: &Weather) -> String {
    match measure {
        Measure::Chance | Measure::Humidity => format!("{value:.0}%"),
        Measure::Amount => format!("{value:.1} {}", if w.fahrenheit { "in" } else { "mm" }),
        Measure::Wind => format!("{value:.0} {}", w.wind_unit()),
        Measure::Uv => format!("UV {value:.0}"),
        Measure::Off | Measure::Temperature => String::new(),
    }
}

/// A bar on a track the row's width, filled from `from` to `to` of 1000, in
/// `fill`'s colors, `grow` of the way out from its start; with a dot at
/// `dot`, glowing with the beat.
fn track(
    from: u16,
    to: u16,
    fill: impl Fn(&cosmic::Theme) -> iced::Background + 'static,
    dot: Option<(u16, Option<f32>)>,
    grow: f32,
) -> Element<'static, Message> {
    // Wide enough to see, even for a day that hardly changes.
    let to = to.max(from.saturating_add(12)).min(1000);
    let from = from.min(to.saturating_sub(12));
    let to = (from + ((to - from) as f32 * grow.clamp(0.0, 1.0)).round() as u16).max(from + 1);
    let space = |n: u16| -> Option<Element<'static, Message>> { (n > 0).then(|| widget::space().width(Length::FillPortion(n)).into()) };
    let bar = container(widget::space())
        .width(Length::FillPortion(to - from))
        .height(Length::Fill)
        .class(theme::Container::custom(move |theme| container::Style {
            background: Some(fill(theme)),
            border: iced::Border { radius: 4.0.into(), ..Default::default() },
            ..Default::default()
        }));
    let filled = widget::Row::new().height(Length::Fixed(8.0)).push_maybe(space(from)).push(bar).push_maybe(space(1000 - to));
    let track = container(filled).width(Length::Fill).class(theme::Container::custom(|theme| container::Style {
        background: Some(Color { a: 0.1, ..Color::from(theme.cosmic().on_bg_color()) }.into()),
        border: iced::Border { radius: 4.0.into(), ..Default::default() },
        ..Default::default()
    }));
    let Some((dot, pulse)) = dot.filter(|_| grow >= 0.95) else { return track.into() };
    let dot = dot.clamp(0, 1000);
    let point = container(widget::space()).width(Length::Fixed(8.0)).height(Length::Fixed(8.0)).class(theme::Container::custom(move |theme| {
        let accent = Color::from(theme.cosmic().accent_color());
        container::Style {
            background: Some(Color::WHITE.into()),
            border: iced::Border { radius: 4.0.into(), width: 1.5, color: theme.cosmic().on_bg_color().into() },
            shadow: match pulse {
                Some(p) => iced::Shadow { color: Color { a: 0.4 + 0.5 * p, ..accent }, offset: iced::Vector::ZERO, blur_radius: 2.0 + 7.0 * p },
                None => iced::Shadow::default(),
            },
            ..Default::default()
        }
    }));
    iced::widget::stack![track, widget::Row::new().push_maybe(space(dot)).push(point).push_maybe(space(1000 - dot))].width(Length::Fill).into()
}

/// Four bars bouncing at time `t`, in the accent: something is playing.
fn equalizer(t: f32) -> Element<'static, Message> {
    (0..4)
        .fold(widget::Row::new().spacing(2).height(Length::Fixed(12.0)).align_y(Alignment::End), |row, i| {
            let level = ((t * (5.0 + i as f32 * 1.7) + i as f32 * 1.3).sin() * 0.5 + 0.5).max(0.15);
            row.push(
                container(widget::space())
                    .width(Length::Fixed(3.0))
                    .height(Length::Fixed(12.0 * level))
                    .class(theme::Container::custom(|theme| container::Style {
                        background: Some(Color::from(theme.cosmic().accent_color()).into()),
                        border: iced::Border { radius: 1.5.into(), ..Default::default() },
                        ..Default::default()
                    })),
            )
        })
        .into()
}

fn cached_timezone(zone: &str) -> Option<jiff::tz::TimeZone> {
    use std::{collections::HashMap, sync::{LazyLock, Mutex}};
    static ZONES: LazyLock<Mutex<HashMap<String, Option<jiff::tz::TimeZone>>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    let mut map = ZONES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cached) = map.get(zone) {
        return cached.clone();
    }
    if map.len() >= 128 {
        map.clear();
    }
    let resolved = jiff::tz::TimeZone::get(zone).ok();
    map.insert(zone.to_string(), resolved.clone());
    resolved
}

/// A notification's icon: its app's, or the file it came with. None
/// without: COSMIC shows no stand-in.
fn notification_icon(n: &Notification, size: u16) -> Option<Element<'_, Message>> {
    Some(if n.icon.starts_with('/') {
        widget::image(n.icon.as_str()).width(size).height(size).into()
    } else if n.icon.is_empty() {
        return None;
    } else {
        icon::icon(icons::app_icon(n.icon.as_str())).size(size).into()
    })
}

/// A small icon button on a row, its name on hover.
fn small_button(icon_name: &'static str, tip: String, message: Message) -> Element<'static, Message> {
    widget::tooltip(
        button::icon(icon::from_name(icon_name)).class(style::card_button()).padding(5).on_press(message),
        text::caption(tip),
        widget::tooltip::Position::Top,
    )
    .into()
}

/// A card's inside as far open as `shown`, 0 to 1: cut off below that much
/// of `height`, about its own.
pub(super) fn fold(body: Element<'_, Message>, shown: f32, height: f32) -> Element<'_, Message> {
    if shown >= 1.0 { body } else { container(body).max_height(shown * height).clip(true).into() }
}

/// A full moon's filled circle or a new moon's ring, 6 px and faint.
fn moon_mark<'a>(full: bool, on_accent: bool) -> Element<'a, Message> {
    container(widget::space())
        .width(6)
        .height(6)
        .class(theme::Container::custom(move |theme| {
            let cosmic = theme.cosmic();
            let color = Color::from(if on_accent { cosmic.accent_button.on } else { cosmic.on_bg_color() }).scale_alpha(0.45);
            container::Style {
                background: full.then(|| color.into()),
                border: iced::Border { radius: 3.0.into(), width: if full { 0.0 } else { 1.0 }, color },
                ..Default::default()
            }
        }))
        .into()
}

/// A carousel's dots, one per item: the current one in the accent, the rest
/// faint, lighting up under the pointer; a click on one goes there.
pub(super) fn carousel_dots<'a>(count: usize, current: usize, on_pick: impl Fn(usize) -> Message) -> Element<'a, Message> {
    let mut row = widget::Row::new().spacing(0).align_y(Alignment::Center);
    for i in 0..count {
        let on = i == current;
        // The button is the dot: its own color by its state, in a wider
        // ring of padding that takes the click.
        let dot = button::custom(widget::space().width(Length::Fixed(7.0)).height(Length::Fixed(7.0)))
            .padding(0)
            .class(theme::Button::Custom {
                active: Box::new(move |_, t| dot_style(t, on, false)),
                disabled: Box::new(move |t| dot_style(t, on, false)),
                hovered: Box::new(move |_, t| dot_style(t, on, true)),
                pressed: Box::new(move |_, t| dot_style(t, on, true)),
            })
            .on_press(on_pick(i));
        // The ring round it takes the click too: the dot alone is small.
        row = row.push(widget::mouse_area(container(dot).padding([6, 5])).on_press(on_pick(i)));
    }
    container(row).center_x(Length::Fill).into()
}

fn dot_style(theme: &cosmic::Theme, on: bool, hovered: bool) -> button::Style {
    let cosmic = theme.cosmic();
    let color = match (on, hovered) {
        (true, _) => Color::from(cosmic.accent_color()),
        (false, true) => Color::from(cosmic.accent_color()).scale_alpha(0.6),
        (false, false) => Color::from(cosmic.on_bg_color()).scale_alpha(0.3),
    };
    let mut style = button::Style::new();
    style.background = Some(color.into());
    style.border_radius = 3.5.into();
    style
}

/// The mark of an app recording or filming: a small dot in `color`.
fn privacy_dot(color: Color) -> Element<'static, Message> {
    container(widget::space())
        .width(8)
        .height(8)
        .class(theme::Container::custom(move |_| container::Style {
            background: Some(color.into()),
            border: iced::Border { radius: 4.0.into(), ..Default::default() },
            ..Default::default()
        }))
        .into()
}
