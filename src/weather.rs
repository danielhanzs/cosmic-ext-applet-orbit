// SPDX-License-Identifier: GPL-3.0-only

//! The weather now and the days ahead, from Open-Meteo: free, without an
//! account. The place is the one set, or the time zone's city.

use jiff::civil;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Weather {
    pub place: String,
    pub temperature: f64,
    pub feels_like: f64,
    pub wind: f64,
    /// Relative humidity, in percent.
    pub humidity: u64,
    pub uv: f64,
    pub condition: Condition,
    pub day: bool,
    /// From today.
    pub days: Vec<Day>,
    /// The next 48 hours, from this one.
    pub hours: Vec<Hour>,
    pub fahrenheit: bool,
    /// The wind in metres a second, not kilometres (or miles) an hour.
    pub ms: bool,
    /// The place's time now, to a quarter hour.
    pub at: civil::DateTime,
    /// The place's offset from UTC, for its time to the minute.
    pub offset: Option<jiff::tz::Offset>,
    /// The next two hours by the quarter, from this one: for the alerts.
    pub quarters: Vec<Quarter>,
    /// Air quality and pollen, when asked for and read.
    pub air: Option<crate::air::Air>,
}

#[derive(Debug, Clone)]
pub struct Quarter {
    pub at: civil::DateTime,
    /// A WMO weather code.
    pub code: u64,
    pub temperature: f64,
    /// In the quarter: mm, or inches with fahrenheit.
    pub precipitation: f64,
}

#[derive(Debug, Clone)]
pub struct Hour {
    pub at: civil::DateTime,
    pub condition: Condition,
    /// The WMO code it's from: hail and freezing rain hide in it.
    pub code: u64,
    pub day: bool,
    pub temperature: f64,
    /// Chance of rain or snow, in percent.
    pub chance: u64,
    /// How much: mm, or inches with fahrenheit.
    pub precipitation: f64,
    pub wind: f64,
    pub humidity: u64,
    pub uv: f64,
}

/// A place found by name, kept with where it is.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Place {
    pub name: String,
    /// Its region and country, to tell same-named places apart.
    pub region: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl Place {
    pub fn label(&self) -> String {
        if self.region.is_empty() { self.name.clone() } else { format!("{}, {}", self.name, self.region) }
    }
}

/// A place's coordinates, to a few meters: its forecast's key.
pub fn key(place: &Place) -> (i64, i64) {
    ((place.latitude * 1e4).round() as i64, (place.longitude * 1e4).round() as i64)
}

#[derive(Debug, Clone)]
pub struct Day {
    pub date: civil::Date,
    pub condition: Condition,
    pub high: f64,
    pub low: f64,
    /// As an hour's, at most; the day's sum; the strongest wind and sun.
    pub chance: u64,
    pub precipitation: f64,
    pub wind: f64,
    pub uv: f64,
    pub sunrise: Option<civil::DateTime>,
    pub sunset: Option<civil::DateTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Storm,
}

impl Condition {
    /// From a WMO weather code.
    pub fn from_code(code: u64) -> Self {
        match code {
            0 => Condition::Clear,
            1 | 2 => Condition::PartlyCloudy,
            3 => Condition::Cloudy,
            45 | 48 => Condition::Fog,
            51..=57 => Condition::Drizzle,
            71..=77 | 85 | 86 => Condition::Snow,
            95..=99 => Condition::Storm,
            _ => Condition::Rain,
        }
    }

    pub fn icon(self, day: bool) -> &'static str {
        match (self, day) {
            (Condition::Clear, true) => "weather-clear-symbolic",
            (Condition::Clear, false) => "weather-clear-night-symbolic",
            (Condition::PartlyCloudy, true) => "weather-few-clouds-symbolic",
            (Condition::PartlyCloudy, false) => "weather-few-clouds-night-symbolic",
            (Condition::Cloudy, _) => "weather-overcast-symbolic",
            (Condition::Fog, _) => "weather-fog-symbolic",
            (Condition::Drizzle, _) => "weather-showers-scattered-symbolic",
            (Condition::Rain, _) => "weather-showers-symbolic",
            (Condition::Snow, _) => "weather-snow-symbolic",
            (Condition::Storm, _) => "weather-storm-symbolic",
        }
    }
}

/// A small JSON document over HTTPS, through the host's curl.
pub(crate) async fn fetch(url: &str) -> Option<Value> {
    let mut cmd = crate::host::command("curl");
    cmd.args(["-q", "-sf", "--globoff", "--proto", "=https", "--max-time", "10", "--max-filesize", "1000000", "--"])
        .arg(url)
        .kill_on_drop(true);
    let out = tokio::time::timeout(std::time::Duration::from_secs(12), cmd.output()).await.ok()?.ok()?;
    out.status.success().then(|| serde_json::from_slice(&out.stdout).ok())?
}

/// "Europe/Budapest" → "Budapest"; "America/New_York" → "New York".
fn time_zone_city() -> Option<String> {
    let tz = jiff::tz::TimeZone::system();
    let name = tz.iana_name()?;
    let city = name.rsplit('/').next()?.replace('_', " ");
    (!city.is_empty() && name.contains('/')).then_some(city)
}

fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Places matching a name, for picking one. `language`: for their names.
/// None: the service couldn't be reached (an empty list is no match).
pub async fn search(query: String, language: String) -> Option<Vec<Place>> {
    let found = fetch(&format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=6&language={}&format=json",
        encoded(query.trim()),
        encoded(&language),
    ))
    .await?;
    // No matches: the reply has no "results" at all.
    let places = found["results"]
        .as_array()
        .map(|results| {
            results
                .iter()
                .filter_map(|r| {
                    let mut region: Vec<&str> =
                        ["admin1", "country"].iter().filter_map(|k| r[*k].as_str()).collect();
                    let name = r["name"].as_str()?;
                    region.retain(|part| *part != name);
                    region.dedup();
                    Some(Place {
                        name: name.to_string(),
                        region: region.join(", "),
                        latitude: r["latitude"].as_f64()?,
                        longitude: r["longitude"].as_f64()?,
                    })
                })
                .fold(Vec::<Place>::new(), |mut places, place| {
                    // The same name and region twice (a city and its district) is one choice.
                    if !places.iter().any(|p| p.label() == place.label()) {
                        places.push(place);
                    }
                    places
                })
        })
        .unwrap_or_default();
    Some(places)
}

/// The weather at `place`, or, without one, at the time zone's city;
/// with `air`, its air quality and pollen too.
impl Weather {
    /// What its wind is measured in.
    pub fn wind_unit(&self) -> &'static str {
        match (self.fahrenheit, self.ms) {
            (true, _) => "mph",
            (false, true) => "m/s",
            (false, false) => "km/h",
        }
    }
}

pub async fn read(place: Option<Place>, language: String, (fahrenheit, ms): (bool, bool), air: bool) -> Option<Weather> {
    let place = match place {
        Some(place) => place,
        None => search(time_zone_city()?, language).await?.into_iter().next()?,
    };
    let units = match (fahrenheit, ms) {
        (true, _) => "&temperature_unit=fahrenheit&wind_speed_unit=mph&precipitation_unit=inch",
        (false, true) => "&wind_speed_unit=ms",
        (false, false) => "",
    };
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}\
         &current=temperature_2m,apparent_temperature,weather_code,is_day,wind_speed_10m,relative_humidity_2m,uv_index\
         &hourly=temperature_2m,weather_code,precipitation_probability,precipitation,wind_speed_10m,is_day,relative_humidity_2m,uv_index\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,precipitation_sum,\
         wind_speed_10m_max,uv_index_max,sunrise,sunset&minutely_15=precipitation,weather_code,temperature_2m&forecast_minutely_15=8\
         &timezone=auto&forecast_days=8&forecast_hours=48{units}",
        place.latitude, place.longitude,
    );
    let air = async { if air { crate::air::read(&place).await } else { None } };
    let (data, air) = futures::join!(fetch(&url), air);
    Some(Weather { air, ms: ms && !fahrenheit, ..parse(&data?, &place.name, fahrenheit)? })
}

/// Today's sunrise or sunset within two hours of `at`: whether it's the
/// sunrise, and the minutes left.
pub fn countdown(at: civil::DateTime, days: &[Day]) -> Option<(bool, u32)> {
    days.iter()
        .flat_map(|d| [d.sunrise.map(|t| (true, t)), d.sunset.map(|t| (false, t))])
        .flatten()
        .filter(|&(_, t)| t > at && t.date() == at.date())
        .map(|(rising, t)| (rising, (at.duration_until(t).as_secs() as u64).div_ceil(60) as u32))
        .find(|&(_, minutes)| minutes <= 120)
}

fn parse(data: &Value, place: &str, fahrenheit: bool) -> Option<Weather> {
    let now = &data["current"];
    let daily = &data["daily"];
    let column = |key: &str| daily[key].as_array().cloned().unwrap_or_default();
    let (dates, codes, highs, lows) =
        (column("time"), column("weather_code"), column("temperature_2m_max"), column("temperature_2m_min"));
    let (chances, sums, winds, uvs, rises, sets) = (
        column("precipitation_probability_max"),
        column("precipitation_sum"),
        column("wind_speed_10m_max"),
        column("uv_index_max"),
        column("sunrise"),
        column("sunset"),
    );
    let number = |list: &[Value], i: usize| list.get(i).and_then(|v| v.as_f64()).unwrap_or(0.0);
    let moment = |list: &[Value], i: usize| list.get(i).and_then(|v| v.as_str()?.parse().ok());
    let days = (0..dates.len())
        .filter_map(|i| {
            Some(Day {
                date: dates[i].as_str()?.parse().ok()?,
                condition: Condition::from_code(codes.get(i)?.as_u64()?),
                high: highs.get(i)?.as_f64()?,
                low: lows.get(i)?.as_f64()?,
                chance: number(&chances, i) as u64,
                precipitation: number(&sums, i),
                wind: number(&winds, i),
                uv: number(&uvs, i),
                sunrise: moment(&rises, i),
                sunset: moment(&sets, i),
            })
        })
        .collect();
    let hourly = &data["hourly"];
    let column = |key: &str| hourly[key].as_array().cloned().unwrap_or_default();
    let (times, codes, temperatures, chances, amounts, winds, is_day, humidities, uvs) = (
        column("time"),
        column("weather_code"),
        column("temperature_2m"),
        column("precipitation_probability"),
        column("precipitation"),
        column("wind_speed_10m"),
        column("is_day"),
        column("relative_humidity_2m"),
        column("uv_index"),
    );
    let hours = (0..times.len())
        .filter_map(|i| {
            Some(Hour {
                at: times[i].as_str()?.parse().ok()?,
                condition: Condition::from_code(codes.get(i)?.as_u64()?),
                code: codes.get(i)?.as_u64()?,
                day: is_day.get(i).and_then(|d| d.as_u64()) != Some(0),
                temperature: temperatures.get(i)?.as_f64()?,
                chance: chances.get(i).and_then(|c| c.as_u64()).unwrap_or(0),
                precipitation: amounts.get(i).and_then(|p| p.as_f64()).unwrap_or(0.0),
                wind: number(&winds, i),
                humidity: number(&humidities, i) as u64,
                uv: number(&uvs, i),
            })
        })
        .take(48)
        .collect::<Vec<Hour>>();
    let quarterly = &data["minutely_15"];
    let column = |key: &str| quarterly[key].as_array().cloned().unwrap_or_default();
    let (times, codes, temperatures, amounts) =
        (column("time"), column("weather_code"), column("temperature_2m"), column("precipitation"));
    let quarters = (0..times.len())
        .filter_map(|i| {
            Some(Quarter {
                at: times[i].as_str()?.parse().ok()?,
                code: codes.get(i)?.as_u64()?,
                temperature: temperatures.get(i)?.as_f64()?,
                precipitation: amounts.get(i).and_then(|p| p.as_f64()).unwrap_or(0.0),
            })
        })
        .collect();
    let at = now["time"].as_str().and_then(|t| t.parse().ok()).or_else(|| Some(hours.first()?.at))?;
    Some(Weather {
        place: place.to_string(),
        temperature: now["temperature_2m"].as_f64()?,
        feels_like: now["apparent_temperature"].as_f64().unwrap_or_default(),
        wind: now["wind_speed_10m"].as_f64().unwrap_or_default(),
        humidity: now["relative_humidity_2m"].as_f64().unwrap_or_default() as u64,
        uv: now["uv_index"].as_f64().unwrap_or_default(),
        condition: Condition::from_code(now["weather_code"].as_u64()?),
        day: now["is_day"].as_u64() != Some(0),
        days,
        hours,
        fahrenheit,
        ms: false,
        at,
        offset: data["utc_offset_seconds"].as_i64().and_then(|s| jiff::tz::Offset::from_seconds(s as i32).ok()),
        quarters,
        air: None,
    })
}

/// A week's made-up forecast from that day, with every kind of weather
/// in it and two days by the hour: for the tests that draw it.
#[cfg(test)]
pub fn sample(today: civil::Date) -> Weather {
    let codes = [0, 2, 3, 45, 61, 71, 95];
    let day = |n: usize| today.saturating_add(jiff::Span::new().days(n as i64));
    let days: Vec<usize> = (0..7).collect();
    let hours: Vec<usize> = (0..48).collect();
    let hour = |h: &usize| day(h / 24).at((h % 24) as i8, 0, 0, 0).to_string();
    let per_day = |f: &dyn Fn(usize) -> Value| Value::Array(days.iter().map(|&n| f(n)).collect());
    let per_hour = |f: &dyn Fn(usize) -> Value| Value::Array(hours.iter().map(|&h| f(h)).collect());
    let data = serde_json::json!({
        "utc_offset_seconds": 3600,
        "current": {
            "time": day(0).at(9, 15, 0, 0).to_string(), "temperature_2m": 21.4, "apparent_temperature": 19.8, "weather_code": 2,
            "is_day": 1, "wind_speed_10m": 12.0, "relative_humidity_2m": 55, "uv_index": 4.2,
        },
        "daily": {
            "time": per_day(&|n| day(n).to_string().into()),
            "weather_code": per_day(&|n| codes[n].into()),
            "temperature_2m_max": per_day(&|n| (18.0 + n as f64 * 1.5).into()),
            "temperature_2m_min": per_day(&|n| (6.0 - n as f64).into()),
            "precipitation_probability_max": per_day(&|n| (n * 15).into()),
            "precipitation_sum": per_day(&|n| (n as f64 * 0.8).into()),
            "wind_speed_10m_max": per_day(&|n| (8.0 + n as f64 * 3.0).into()),
            "uv_index_max": per_day(&|n| (1.0 + n as f64).into()),
            "sunrise": per_day(&|n| day(n).at(6, 20, 0, 0).to_string().into()),
            "sunset": per_day(&|n| day(n).at(19, 40, 0, 0).to_string().into()),
        },
        "hourly": {
            "time": Value::Array(hours.iter().map(|h| hour(h).into()).collect()),
            "weather_code": per_hour(&|h| codes[h % codes.len()].into()),
            "temperature_2m": per_hour(&|h| (12.0 + 8.0 * ((h % 24) as f64 / 24.0 * std::f64::consts::TAU).sin()).into()),
            "precipitation_probability": per_hour(&|h| ((h * 7) % 100).into()),
            "precipitation": per_hour(&|h| (((h * 3) % 10) as f64 * 0.3).into()),
            "wind_speed_10m": per_hour(&|h| (5.0 + (h % 12) as f64).into()),
            "is_day": per_hour(&|h| u64::from((7..20).contains(&(h % 24))).into()),
            "relative_humidity_2m": per_hour(&|h| (40 + h % 50).into()),
            "uv_index": per_hour(&|h| ((h % 24) as f64 / 4.0).into()),
        },
    });
    parse(&data, "Vienna", false).expect("a forecast")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_is_a_week_and_two_days_of_hours() {
        let w = sample(civil::date(2026, 12, 9));
        assert_eq!((w.days.len(), w.hours.len()), (7, 48));
        assert_eq!(w.days[6].condition, Condition::Storm);
        assert_eq!(w.hours[25].at, civil::date(2026, 12, 10).at(1, 0, 0, 0));
    }

    #[test]
    fn reads_a_forecast() {
        let data: Value = serde_json::from_str(
            r#"{"current":{"time":"2026-10-30T22:15","temperature_2m":14.9,"apparent_temperature":12.8,"weather_code":2,"is_day":0,"wind_speed_10m":5.0},
               "daily":{"time":["2026-10-30","2026-10-31"],"weather_code":[61,0],"temperature_2m_max":[16.1,18.0],"temperature_2m_min":[8.2,9.0],
                 "precipitation_sum":[3.5,0.0],"uv_index_max":[2.1,4.0],"sunrise":["2026-10-30T06:20","2026-10-31T06:22"],"sunset":["2026-10-30T16:40","2026-10-31T16:38"]},
               "hourly":{"time":["2026-10-30T22:00","2026-10-30T23:00"],"weather_code":[0,61],"temperature_2m":[14.0,13.5],
                 "precipitation_probability":[5,60],"precipitation":[0.0,1.2],"wind_speed_10m":[4.0,7.5],"is_day":[0,0]}}"#,
        )
        .unwrap();
        let w = parse(&data, "Budapest", false).unwrap();
        assert_eq!(w.condition, Condition::PartlyCloudy);
        assert!(!w.day);
        assert_eq!(w.days.len(), 2);
        assert_eq!(w.days[0].condition, Condition::Rain);
        assert_eq!(w.days[1].date, civil::date(2026, 10, 31));
        assert_eq!(w.hours.len(), 2);
        assert_eq!(w.hours[1].at, civil::date(2026, 10, 30).at(23, 0, 0, 0));
        assert_eq!((w.days[0].precipitation, w.days[0].chance, w.days[1].uv), (3.5, 0, 4.0));
        assert_eq!(w.days[0].sunset, Some(civil::date(2026, 10, 30).at(16, 40, 0, 0)));
        assert_eq!((w.hours[1].condition, w.hours[1].chance, w.hours[1].precipitation), (Condition::Rain, 60, 1.2));
        assert_eq!(w.at, civil::date(2026, 10, 30).at(22, 15, 0, 0));
        assert_eq!(Condition::from_code(95), Condition::Storm);
        assert_eq!(encoded("São Paulo"), "S%C3%A3o%20Paulo");
    }

    #[test]
    fn sun_countdown_within_two_hours() {
        let day = |h: i8, m: i8| civil::date(2026, 12, 1).at(h, m, 0, 0);
        let today = Day {
            date: civil::date(2026, 12, 1),
            condition: Condition::Clear,
            high: 5.0,
            low: 0.0,
            chance: 0,
            precipitation: 0.0,
            wind: 0.0,
            uv: 0.0,
            sunrise: Some(day(7, 10)),
            sunset: Some(day(16, 0)),
        };
        let days = [today];
        assert_eq!(countdown(day(14, 40), &days), Some((false, 80)));
        assert_eq!(countdown(day(5, 10), &days), Some((true, 120)));
        assert_eq!(countdown(day(13, 59), &days), None, "two hours and a minute");
        assert_eq!(countdown(day(12, 0), &days), None);
        assert_eq!(countdown(day(16, 0), &days), None, "set already");
        assert_eq!(countdown(day(15, 59).saturating_add(jiff::Span::new().seconds(30)), &days), Some((false, 1)));
    }
}
