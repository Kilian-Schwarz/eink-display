//! Wetter von open-meteo. Zeiten in Ortszeit der angefragten Koordinaten.

use eink_core::{FetchError, Weather, WeatherDay, WeatherHour};
use serde::Deserialize;

pub(crate) fn url(base: &str, lat: &str, lon: &str) -> Result<String, FetchError> {
    let number = |v: &str, max: f64| {
        v.trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.abs() <= max)
            .ok_or(FetchError::NotConfigured)
    };
    let (lat, lon) = (number(lat, 90.0)?, number(lon, 180.0)?);
    Ok(format!(
        "{base}?latitude={lat:.4}&longitude={lon:.4}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m\
         &hourly=temperature_2m,weather_code,precipitation\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,precipitation_sum\
         &forecast_days=7&timezone=auto"
    ))
}

#[derive(Deserialize)]
struct Response {
    current: Current,
    #[serde(default)]
    daily: Daily,
    #[serde(default)]
    hourly: Hourly,
}

#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    weather_code: u16,
    apparent_temperature: Option<f64>,
    relative_humidity_2m: Option<f64>,
    wind_speed_10m: Option<f64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Daily {
    time: Vec<String>,
    weather_code: Vec<Option<u16>>,
    temperature_2m_max: Vec<Option<f64>>,
    temperature_2m_min: Vec<Option<f64>>,
    sunrise: Vec<Option<String>>,
    sunset: Vec<Option<String>>,
    precipitation_sum: Vec<Option<f64>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Hourly {
    time: Vec<String>,
    temperature_2m: Vec<Option<f64>>,
    weather_code: Vec<Option<u16>>,
    precipitation: Vec<Option<f64>>,
}

fn at<T: Copy>(values: &[Option<T>], i: usize) -> Option<T> {
    values.get(i).copied().flatten()
}

pub(crate) fn parse(body: &[u8]) -> Result<Weather, FetchError> {
    let r: Response = serde_json::from_slice(body).map_err(|_| FetchError::Invalid)?;
    let (d, h) = (&r.daily, &r.hourly);
    let daily = d
        .time
        .iter()
        .enumerate()
        .filter_map(|(i, date)| {
            Some(WeatherDay {
                date: date.parse().ok()?,
                min: at(&d.temperature_2m_min, i)?,
                max: at(&d.temperature_2m_max, i)?,
                code: at(&d.weather_code, i)?,
                rain_mm: at(&d.precipitation_sum, i),
            })
        })
        .collect();
    let hourly = h
        .time
        .iter()
        .enumerate()
        .filter_map(|(i, time)| {
            Some(WeatherHour {
                at: time.parse().ok()?,
                temp: at(&h.temperature_2m, i)?,
                code: at(&h.weather_code, i)?,
                rain_mm: at(&h.precipitation, i).unwrap_or(0.0),
            })
        })
        .collect();
    let first = |v: &[Option<String>]| v.first()?.as_deref()?.parse().ok();
    Ok(Weather {
        temp: r.current.temperature_2m,
        feels_like: r.current.apparent_temperature,
        code: r.current.weather_code,
        humidity: r.current.relative_humidity_2m,
        wind_kmh: r.current.wind_speed_10m,
        sunrise: first(&d.sunrise),
        sunset: first(&d.sunset),
        daily,
        hourly,
    })
}
