// SPDX-License-Identifier: GPL-3.0-only

//! Weather worth a notification: rain or snow about to start, hail, ice.
//! Each once per spell; the forecast forgetting it ends the spell.

use jiff::{ToSpan, civil};

use crate::{
    i18n::{self, T},
    weather::Weather,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Rain,
    Snow,
    Hail,
    Ice,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub kind: Kind,
    pub at: civil::DateTime,
    /// Rain's heaviest quarter, in mm an hour.
    pub rate: f64,
    pub temperature: f64,
}

impl Alert {
    /// The notification's summary and body.
    pub fn text(&self) -> (String, String) {
        let summary = match self.kind {
            Kind::Rain if self.rate >= 7.6 => T.weather_alert_heavy_rain,
            Kind::Rain if self.rate < 2.5 => T.weather_alert_light_rain,
            Kind::Rain => T.weather_alert_rain,
            Kind::Snow => T.weather_alert_snow,
            Kind::Hail => T.weather_alert_hail,
            Kind::Ice => T.weather_alert_ice,
        };
        let clock = i18n::clock(self.at.time());
        // Already in the forecast's unit; + 0.0 so -0.3 reads 0°.
        let body = if self.kind == Kind::Ice { format!("{clock} · {:.0}°", self.temperature.round() + 0.0) } else { clock };
        (summary.to_string(), body)
    }
}

fn snowy(code: u64) -> bool {
    matches!(code, 71..=77 | 85 | 86)
}

fn freezing(code: u64) -> bool {
    matches!(code, 56 | 57 | 66 | 67)
}

/// Rain, snow, hail and ice ahead: rain and snow in the next hour (by the
/// quarter), hail in the next two, ice in the next three. Ones already
/// under way count too, with `at` not after now.
fn ahead(w: &Weather) -> Vec<Alert> {
    let mm = |p: f64| if w.fahrenheit { p * 25.4 } else { p };
    let cold = |t: f64| (if w.fahrenheit { (t - 32.0) / 1.8 } else { t }) <= 1.0;
    let icy = |code: u64, t: f64, p: f64| freezing(code) || (p > 0.0 && cold(t) && !snowy(code));
    let until = |span: jiff::Span| w.at.saturating_add(span);
    let mut found: Vec<Alert> = Vec::new();

    // A quarter still running counts as now.
    let soon: Vec<_> =
        w.quarters.iter().filter(|q| q.at.saturating_add(15.minutes()) > w.at && q.at <= until(60.minutes())).collect();
    let wet = |q: &&crate::weather::Quarter| mm(q.precipitation) >= 0.1;
    if let Some(first) = soon.iter().find(|q| wet(q)) {
        let kind = match first.code {
            code if icy(code, first.temperature, first.precipitation) => Kind::Ice,
            code if snowy(code) => Kind::Snow,
            _ => Kind::Rain,
        };
        let heaviest = soon.iter().skip_while(|q| q.at < first.at).take_while(|q| wet(q)).map(|q| mm(q.precipitation)).fold(0.0, f64::max);
        found.push(Alert { kind, at: first.at, rate: heaviest * 4.0, temperature: first.temperature });
    }

    let hours = |span: jiff::Span| w.hours.iter().filter(move |h| h.at.saturating_add(1.hour()) > w.at && h.at <= until(span));
    let hail = hours(2.hours()).find(|h| matches!(h.code, 96 | 99)).map(|h| (Kind::Hail, h));
    let ice = hours(3.hours()).find(|h| icy(h.code, h.temperature, h.precipitation)).map(|h| (Kind::Ice, h));
    for (kind, h) in hail.into_iter().chain(ice) {
        if !found.iter().any(|a| a.kind == kind) {
            found.push(Alert { kind, at: h.at, rate: 0.0, temperature: h.temperature });
        }
    }
    found
}

/// The alerts not yet given. `alerted`: the kinds given whose spell goes on;
/// a kind leaves it once the forecast no longer has it.
pub fn new(w: &Weather, alerted: &mut Vec<Kind>) -> Vec<Alert> {
    let found = ahead(w);
    alerted.retain(|kind| found.iter().any(|a| a.kind == *kind));
    let mut new = Vec::new();
    for alert in found {
        if alerted.contains(&alert.kind) {
            continue;
        }
        alerted.push(alert.kind);
        // Rain already falling needs no warning; it's kept so it isn't
        // announced when it pauses a quarter.
        if alert.at > w.at || matches!(alert.kind, Kind::Hail | Kind::Ice) {
            new.push(alert);
        }
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::{Condition, Hour, Quarter};

    fn at(hour: i8, minute: i8) -> civil::DateTime {
        civil::date(2026, 12, 1).at(hour, minute, 0, 0)
    }

    /// Now 11:30; quarters from 11:30 with these amounts; hours from 11:00.
    fn weather(quarters: &[(u64, f64)], hours: &[(u64, f64, f64)]) -> Weather {
        Weather {
            place: "Vienna".into(),
            temperature: 10.0,
            feels_like: 10.0,
            wind: 0.0,
            humidity: 50,
            uv: 0.0,
            condition: Condition::Cloudy,
            day: true,
            days: Vec::new(),
            hours: hours
                .iter()
                .enumerate()
                .map(|(i, &(code, temperature, precipitation))| Hour {
                    at: at(11 + i as i8, 0),
                    condition: Condition::from_code(code),
                    code,
                    day: true,
                    temperature,
                    chance: 0,
                    precipitation,
                    wind: 0.0,
                    humidity: 50,
                    uv: 0.0,
                })
                .collect(),
            fahrenheit: false,
            ms: false,
            at: at(11, 30),
            offset: None,
            quarters: quarters
                .iter()
                .enumerate()
                .map(|(i, &(code, precipitation))| Quarter {
                    at: at(11, 30).saturating_add((15 * i as i64).minutes()),
                    code,
                    temperature: 10.0,
                    precipitation,
                })
                .collect(),
            air: None,
        }
    }

    #[test]
    fn rain_in_half_an_hour_once() {
        let w = weather(&[(3, 0.0), (3, 0.0), (61, 0.3), (63, 2.5)], &[(3, 10.0, 0.0)]);
        let mut alerted = Vec::new();
        let alerts = new(&w, &mut alerted);
        assert_eq!(alerts.len(), 1);
        assert_eq!((alerts[0].kind, alerts[0].at), (Kind::Rain, at(12, 0)));
        assert_eq!(alerts[0].rate, 10.0, "heavy: 2.5 mm a quarter");
        // The next refresh: the same rain, no second alert.
        assert!(new(&w, &mut alerted).is_empty());
        // Raining now: still the same spell.
        let raining = weather(&[(61, 0.4), (61, 0.4)], &[(61, 10.0, 1.0)]);
        assert!(new(&raining, &mut alerted).is_empty());
        // Dry for the hour ahead ends it; the next rain is announced again.
        assert!(new(&weather(&[(3, 0.0); 5], &[]), &mut alerted).is_empty());
        assert!(alerted.is_empty());
        assert_eq!(new(&w, &mut alerted).len(), 1);
    }

    #[test]
    fn rain_already_falling_is_not_announced() {
        let mut alerted = Vec::new();
        assert!(new(&weather(&[(61, 0.4), (61, 0.4)], &[]), &mut alerted).is_empty());
        assert_eq!(alerted, [Kind::Rain]);
    }

    #[test]
    fn hail_in_the_next_two_hours() {
        let w = weather(&[(3, 0.0)], &[(3, 20.0, 0.0), (3, 20.0, 0.0), (96, 20.0, 5.0)]);
        let alerts = new(&w, &mut Vec::new());
        assert_eq!(alerts.iter().map(|a| (a.kind, a.at)).collect::<Vec<_>>(), [(Kind::Hail, at(13, 0))]);
        // Three hours away is too far yet.
        let later = weather(&[(3, 0.0)], &[(3, 20.0, 0.0), (3, 20.0, 0.0), (3, 20.0, 0.0), (99, 20.0, 5.0)]);
        assert!(new(&later, &mut Vec::new()).is_empty());
    }

    #[test]
    fn freezing_rain_and_cold_rain_are_ice() {
        let w = weather(&[(3, 0.0)], &[(3, 0.0, 0.0), (66, -1.0, 0.5)]);
        let alerts = new(&w, &mut Vec::new());
        assert_eq!(alerts.iter().map(|a| (a.kind, a.at)).collect::<Vec<_>>(), [(Kind::Ice, at(12, 0))]);
        // Rain at 0.5 °C, a quarter away: ice, not rain.
        let mut cold = weather(&[(3, 0.0), (61, 0.3)], &[]);
        cold.quarters[1].temperature = 0.5;
        assert_eq!(new(&cold, &mut Vec::new())[0].kind, Kind::Ice);
        // Snow is snow.
        let snow = weather(&[(3, 0.0), (73, 0.3)], &[(73, -2.0, 1.0)]);
        assert_eq!(new(&snow, &mut Vec::new()).iter().map(|a| a.kind).collect::<Vec<_>>(), [Kind::Snow]);
    }
}
