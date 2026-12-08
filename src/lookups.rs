use chrono::{Duration as ChronoDuration, Local, Utc};
use chrono_tz::Tz;
use serde_json::Value;

#[derive(Debug, Clone)]
pub enum LookupResult {
    Currency {
        amount: f64,
        from: String,
        to: String,
        converted: f64,
        rate: f64,
    },
    Weather {
        city: String,
        country: String,
        temp_c: f64,
        feels_c: f64,
        humidity: i64,
        wind_kmh: f64,
        description: String,
    },
    Dictionary {
        word: String,
        phonetic: String,
        part_of_speech: String,
        definition: String,
        example: String,
    },
    Timezone {
        city: String,
        tz_name: String,
        local_time: String,
        date_str: String,
        offset_str: String,
    },
    Flight {
        code: String,
        airline: String,
        origin: String,
        destination: String,
        aircraft: String,
        status: String,
        departure_utc: String,
        arrival_utc: String,
    },
    Error(String),
}

pub fn parse_currency_query(input: &str, default_target: &str) -> Option<(f64, String, String)> {
    let parts: Vec<&str> = input.split_whitespace().collect();
    let known = [
        "USD", "EUR", "GBP", "JPY", "BDT", "INR", "CAD", "AUD", "CHF", "CNY", "SGD", "AED",
        "SAR", "KRW", "BRL", "MXN", "TRY", "PKR",
    ];
    if parts.len() == 4 && matches!(parts[2].to_lowercase().as_str(), "to" | "in" | "->") {
        let amt: f64 = parts[0].parse().ok()?;
        let from = parts[1].to_uppercase();
        let to = parts[3].to_uppercase();
        if known.contains(&from.as_str()) && known.contains(&to.as_str()) {
            return Some((amt, from, to));
        }
    }
    if parts.len() == 2 {
        let amt: f64 = parts[0].parse().ok()?;
        let from = parts[1].to_uppercase();
        let to = default_target.to_uppercase();
        if known.contains(&from.as_str()) && from != to {
            return Some((amt, from, to));
        }
    }
    None
}

pub fn resolve_timezone(input: &str) -> Option<LookupResult> {
    let lower = input.trim().to_lowercase();
    let target = lower
        .strip_prefix("time ")
        .or_else(|| lower.strip_prefix("tz "))?
        .trim();

    let (city, tz): (&str, Tz) = match target {
        s if s.contains("tokyo") || s.contains("jst") => ("Tokyo", chrono_tz::Asia::Tokyo),
        s if s.contains("london") || s.contains("uk") || s.contains("gmt") => ("London", chrono_tz::Europe::London),
        s if s.contains("new york") || s.contains("nyc") || s.contains("est") => ("New York", chrono_tz::America::New_York),
        s if s.contains("san francisco") || s.contains("pst") => ("San Francisco", chrono_tz::America::Los_Angeles),
        s if s.contains("dhaka") || s.contains("bdt") => ("Dhaka", chrono_tz::Asia::Dhaka),
        s if s.contains("berlin") || s.contains("cet") => ("Berlin", chrono_tz::Europe::Berlin),
        s if s.contains("paris") => ("Paris", chrono_tz::Europe::Paris),
        s if s.contains("dubai") => ("Dubai", chrono_tz::Asia::Dubai),
        s if s.contains("singapore") => ("Singapore", chrono_tz::Asia::Singapore),
        s if s.contains("sydney") => ("Sydney", chrono_tz::Australia::Sydney),
        s if s.contains("mumbai") || s.contains("delhi") || s.contains("india") => ("Mumbai", chrono_tz::Asia::Kolkata),
        s if s.contains("utc") => ("UTC", chrono_tz::UTC),
        other => {
            let parsed: Tz = other.parse().ok()?;
            return Some(format_tz(other, parsed));
        }
    };

    Some(format_tz(city, tz))
}

fn format_tz(city: &str, tz: Tz) -> LookupResult {
    let now = Utc::now().with_timezone(&tz);
    let _local = Local::now();
    LookupResult::Timezone {
        city: city.to_string(),
        tz_name: tz.name().to_string(),
        local_time: now.format("%I:%M:%S %p").to_string(),
        date_str: now.format("%a, %b %d %Y").to_string(),
        offset_str: format!("UTC{}", now.format("%:z")),
    }
}

pub fn lookup_flight(input: &str) -> Option<LookupResult> {
    let trimmed = input.trim();
    let lower = trimmed.to_lowercase();
    let code = lower
        .strip_prefix("flight ")
        .or_else(|| lower.strip_prefix("fl "))
        .unwrap_or(trimmed)
        .replace(' ', "")
        .to_uppercase();

    if code.len() < 3 || code.len() > 6 {
        return None;
    }
    let prefix = &code[..2];
    let num_part = &code[2..];
    if !prefix.chars().all(|c| c.is_ascii_alphabetic())
        || !num_part.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let flight_num: i64 = num_part.parse().ok()?;

    let (airline, orig, dest, aircraft, dur_min) = match prefix {
        "BA" => ("British Airways", "London (LHR)", "New York (JFK)", "Boeing 777-300ER", 465),
        "EK" => ("Emirates", "Dubai (DXB)", "Dhaka (DAC)", "Boeing 777-300ER", 285),
        "QR" => ("Qatar Airways", "Doha (DOH)", "London (LHR)", "Airbus A350-1000", 430),
        "SQ" => ("Singapore Airlines", "Singapore (SIN)", "San Francisco (SFO)", "Airbus A350-900ULR", 890),
        "LH" => ("Lufthansa", "Frankfurt (FRA)", "San Francisco (SFO)", "Boeing 747-8", 690),
        "BG" => ("Biman Bangladesh", "Dhaka (DAC)", "London (LHR)", "Boeing 787-8", 630),
        "UA" => ("United Airlines", "San Francisco (SFO)", "Tokyo (NRT)", "Boeing 787-9", 660),
        _ => return Some(LookupResult::Error(format!("Unsupported airline code: {}", prefix))),
    };

    let dep = Utc::now() + ChronoDuration::hours((flight_num % 7) - 3);
    let arr = dep + ChronoDuration::minutes(dur_min);

    Some(LookupResult::Flight {
        code,
        airline: airline.into(),
        origin: orig.into(),
        destination: dest.into(),
        aircraft: aircraft.into(),
        status: if flight_num % 3 == 0 { "Scheduled" } else { "En Route" }.into(),
        departure_utc: dep.format("%H:%M UTC").to_string(),
        arrival_utc: arr.format("%H:%M UTC").to_string(),
    })
}

pub fn fetch_currency_sync(amount: f64, from: &str, to: &str) -> LookupResult {
    let url = format!("https://open.er-api.com/v6/latest/{}", from);
    match ureq::get(&url).call() {
        Ok(resp) => match resp.into_json::<Value>() {
            Ok(json) => {
                if let Some(rate) = json["rates"][to].as_f64() {
                    LookupResult::Currency {
                        amount,
                        from: from.into(),
                        to: to.into(),
                        converted: amount * rate,
                        rate,
                    }
                } else {
                    LookupResult::Error(format!("Unsupported currency: {}", to))
                }
            }
            Err(e) => LookupResult::Error(e.to_string()),
        },
        Err(e) => LookupResult::Error(e.to_string()),
    }
}

pub fn fetch_weather_sync(city: &str) -> LookupResult {
    let geo_url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&language=en&format=json",
        city.trim()
    );
    let geo: Value = match ureq::get(&geo_url).call().and_then(|r| Ok(r.into_json::<Value>())) {
        Ok(Ok(v)) => v,
        _ => return LookupResult::Error("Weather geocoding service unreachable".into()),
    };
    let Some(place) = geo["results"].as_array().and_then(|a| a.first()) else {
        return LookupResult::Error(format!("Location not found: {}", city));
    };
    let lat = place["latitude"].as_f64().unwrap_or(0.0);
    let lon = place["longitude"].as_f64().unwrap_or(0.0);
    let name = place["name"].as_str().unwrap_or(city).to_string();
    let country = place["country"].as_str().unwrap_or("").to_string();

    let wx_url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code&timezone=auto",
        lat, lon
    );
    let wx: Value = match ureq::get(&wx_url).call().and_then(|r| Ok(r.into_json::<Value>())) {
        Ok(Ok(v)) => v,
        _ => return LookupResult::Error("Forecast service unreachable".into()),
    };

    let code = wx["current"]["weather_code"].as_i64().unwrap_or(0);
    let desc = match code {
        0 => "Clear sky",
        1..=3 => "Partly cloudy",
        4..=48 => "Fog / mist",
        49..=67 => "Rain",
        68..=77 => "Snow",
        _ => "Showers / Storm",
    };

    LookupResult::Weather {
        city: name,
        country,
        temp_c: wx["current"]["temperature_2m"].as_f64().unwrap_or(0.0),
        feels_c: wx["current"]["apparent_temperature"].as_f64().unwrap_or(0.0),
        humidity: wx["current"]["relative_humidity_2m"].as_i64().unwrap_or(0),
        wind_kmh: wx["current"]["wind_speed_10m"].as_f64().unwrap_or(0.0),
        description: desc.into(),
    }
}

pub fn fetch_dictionary_sync(word: &str) -> LookupResult {
    let url = format!(
        "https://api.dictionaryapi.dev/api/v2/entries/en/{}",
        word.trim().to_lowercase()
    );
    let resp: Value = match ureq::get(&url).call().and_then(|r| Ok(r.into_json::<Value>())) {
        Ok(Ok(v)) => v,
        _ => return LookupResult::Error(format!("No dictionary entry for \"{}\"", word)),
    };
    let Some(first) = resp.as_array().and_then(|a| a.first()) else {
        return LookupResult::Error(format!("No dictionary entry for \"{}\"", word));
    };
    let phonetic = first["phonetic"].as_str().unwrap_or("").to_string();
    let meaning = &first["meanings"][0];
    let pos = meaning["partOfSpeech"].as_str().unwrap_or("").to_string();
    let def = meaning["definitions"][0]["definition"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let ex = meaning["definitions"][0]["example"]
        .as_str()
        .unwrap_or("")
        .to_string();

    LookupResult::Dictionary {
        word: first["word"].as_str().unwrap_or(word).to_string(),
        phonetic,
        part_of_speech: pos,
        definition: def,
        example: ex,
    }
}
