use quick_xml::events::Event;
use quick_xml::Reader;
use serde_json::{json, Value};
use std::time::Duration;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

fn client(timeout_secs: u64) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(UA)
        .build()
        .map_err(|e| e.to_string())
}

// ─────────────────────────── Погода (Open-Meteo, без API-ключа) ───────────────────────────

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Приводит город из разговорной формы («в Москве», «в Питере») к именительному падежу.
fn city_candidates(raw: &str) -> Vec<String> {
    let lower = raw.trim().to_lowercase().replace('ё', "е");
    let mut out: Vec<String> = Vec::new();
    let dict: &[(&str, &str)] = &[
        ("москве", "Москва"),
        ("питере", "Санкт-Петербург"),
        ("петербурге", "Санкт-Петербург"),
        ("спб", "Санкт-Петербург"),
        ("балашове", "Балашов"),
        ("саратове", "Саратов"),
        ("самаре", "Самара"),
        ("казани", "Казань"),
        ("новосибирске", "Новосибирск"),
        ("екатеринбурге", "Екатеринбург"),
        ("нижнем новгороде", "Нижний Новгород"),
        ("ростове", "Ростов-на-Дону"),
        ("краснодаре", "Краснодар"),
        ("воронеже", "Воронеж"),
        ("твери", "Тверь"),
        ("сочи", "Сочи"),
        ("уфе", "Уфа"),
        ("перми", "Пермь"),
        ("волгограде", "Волгоград"),
        ("красноярске", "Красноярск"),
        ("омске", "Омск"),
        ("челябинске", "Челябинск"),
        ("иркутске", "Иркутск"),
        ("владивостоке", "Владивосток"),
        ("туле", "Тула"),
        ("рязани", "Рязань"),
        ("пензе", "Пенза"),
        ("липецке", "Липецк"),
        ("тамбове", "Тамбов"),
        ("курске", "Курск"),
        ("орле", "Орёл"),
        ("белгороде", "Белгород"),
        ("ставрополе", "Ставрополь"),
        ("архангельске", "Архангельск"),
        ("мурманске", "Мурманск"),
        ("ярославле", "Ярославль"),
        ("иванове", "Иваново"),
        ("брянске", "Брянск"),
        ("калуге", "Калуга"),
        ("смоленске", "Смоленск"),
        ("ульяновске", "Ульяновск"),
        ("тольятти", "Тольятти"),
        ("ижевске", "Ижевск"),
        ("оренбурге", "Оренбург"),
        ("кемерово", "Кемерово"),
        ("томске", "Томск"),
        ("барнауле", "Барнаул"),
        ("новокузнецке", "Новокузнецк"),
        ("астрахани", "Астрахань"),
        ("махачкале", "Махачкала"),
        ("грозном", "Грозный"),
    ];
    if let Some((_, city)) = dict.iter().find(|(k, _)| *k == lower) {
        out.push((*city).to_string());
    }
    out.push(capitalize(&lower));
    if let Some(stem) = lower.strip_suffix('е') {
        out.push(capitalize(&format!("{stem}а")));
    }
    if let Some(stem) = lower.strip_suffix('и') {
        out.push(capitalize(&format!("{stem}ь")));
    }
    if let Some(stem) = lower.strip_suffix('у') {
        out.push(capitalize(&format!("{stem}а")));
    }
    if let Some(stem) = lower.strip_suffix("ом") {
        out.push(capitalize(stem));
    }
    let mut unique = Vec::new();
    for c in out {
        if !c.is_empty() && !unique.contains(&c) {
            unique.push(c);
        }
    }
    unique
}

fn get_json_retry(client: &reqwest::blocking::Client, url: &str, attempts: usize) -> Option<Value> {
    for attempt in 0..attempts {
        match client.get(url).send() {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(v) = resp.json::<Value>() {
                    return Some(v);
                }
            }
            _ => {}
        }
        if attempt + 1 < attempts {
            std::thread::sleep(Duration::from_millis(350));
        }
    }
    None
}

fn geocode(client: &reqwest::blocking::Client, name: &str) -> Option<(f64, f64, String)> {
    let url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&language=ru&format=json",
        urlencoding::encode(name)
    );
    let v = get_json_retry(client, &url, 2)?;
    let first = v["results"].as_array()?.first()?.clone();
    let lat = first["latitude"].as_f64()?;
    let lon = first["longitude"].as_f64()?;
    let display = first["name"]
        .as_str()
        .map(|s| s.to_string())
        .unwrap_or_else(|| name.to_string());
    Some((lat, lon, display))
}

fn weather_description(code: i64) -> &'static str {
    match code {
        0 => "ясно",
        1 => "почти ясно",
        2 => "переменная облачность",
        3 => "пасмурно",
        45 | 48 => "туман",
        51 | 53 | 55 => "морось",
        56 | 57 => "ледяная морось",
        61 => "небольшой дождь",
        63 => "дождь",
        65 => "сильный дождь",
        66 | 67 => "ледяной дождь",
        71 => "небольшой снег",
        73 => "снег",
        75 => "сильный снег",
        77 => "снежные зёрна",
        80 => "небольшой ливень",
        81 => "ливень",
        82 => "сильный ливень",
        85 | 86 => "снегопад",
        95 => "гроза",
        96 | 99 => "гроза с градом",
        _ => "облачно",
    }
}

pub fn weather(city_query: &str) -> String {
    let client = match client(10) {
        Ok(c) => c,
        Err(e) => return format!("Ошибка погоды: {e}"),
    };
    let mut found = None;
    for candidate in city_candidates(city_query) {
        if let Some((lat, lon, name)) = geocode(&client, &candidate) {
            found = Some((lat, lon, name));
            break;
        }
    }
    let Some((lat, lon, name)) = found else {
        return format!("Город «{}» не найден", city_query.trim());
    };

    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m\
         &daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=1&wind_speed_unit=ms"
    );
    let Some(v) = get_json_retry(&client, &url, 3) else {
        return "Ошибка погоды: сервис недоступен".into();
    };
    let cur = &v["current"];
    let daily = &v["daily"];
    let temp = cur["temperature_2m"].as_f64().unwrap_or(f64::NAN);
    if temp.is_nan() {
        return "Ошибка погоды: нет данных".into();
    }
    let feels = cur["apparent_temperature"].as_f64().unwrap_or(temp);
    let humidity = cur["relative_humidity_2m"].as_f64().unwrap_or(0.0);
    let wind = cur["wind_speed_10m"].as_f64().unwrap_or(0.0);
    let code = cur["weather_code"].as_i64().unwrap_or(0);
    let tmin = daily["temperature_2m_min"][0].as_f64().unwrap_or(f64::NAN);
    let tmax = daily["temperature_2m_max"][0].as_f64().unwrap_or(f64::NAN);

    let mut text = format!(
        "{name}: {temp:+.0}° (ощущается как {feels:+.0}°), {}, влажность {humidity:.0}%, ветер {wind:.0} м/с",
        weather_description(code)
    );
    if !tmin.is_nan() && !tmax.is_nan() {
        text.push_str(&format!(", днём от {tmin:+.0}° до {tmax:+.0}°"));
    }
    text
}

// ─────────────────────────── Новости (RSS) ───────────────────────────

pub fn news() -> String {
    let client = match client(10) {
        Ok(c) => c,
        Err(_) => return "Новости временно недоступны".into(),
    };
    let resp = match client.get("https://lenta.ru/rss").send() {
        Ok(r) => r,
        Err(_) => return "Новости временно недоступны".into(),
    };
    if !resp.status().is_success() {
        return "Новости временно недоступны".into();
    }
    let body = match resp.text() {
        Ok(t) => t,
        Err(_) => return "Новости временно недоступны".into(),
    };

    let mut reader = Reader::from_reader(body.as_bytes());
    let mut buf = Vec::new();
    let mut in_item = false;
    let mut in_title = false;
    let mut current = String::new();
    let mut titles: Vec<String> = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.local_name();
                let name = name.as_ref();
                if name == "item" {
                    in_item = true;
                    current.clear();
                } else if name == "title" && in_item {
                    in_title = true;
                }
            }
            Ok(Event::Text(e)) if in_title => {
                let raw = e.as_ref().to_string();
                let decoded = quick_xml::escape::unescape(&raw)
                    .map(|c| c.into_owned())
                    .unwrap_or(raw);
                current.push_str(&decoded);
            }
            Ok(Event::End(e)) => {
                let name = e.local_name();
                let name = name.as_ref();
                if name == "title" {
                    in_title = false;
                } else if name == "item" {
                    in_item = false;
                    let title = current.trim().to_string();
                    if !title.is_empty() {
                        titles.push(title);
                    }
                    if titles.len() >= 3 {
                        break;
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    if titles.is_empty() {
        "Новости не загружены".into()
    } else {
        format!("Новости: {}", titles.join(". "))
    }
}

// ─────────────────────────── Курсы валют (ЦБ РФ) ───────────────────────────

pub fn currency() -> String {
    let client = match client(10) {
        Ok(c) => c,
        Err(_) => return "Не удалось получить курс валют, сэр.".into(),
    };
    let result = (|| -> Option<String> {
        let v: Value = client
            .get("https://www.cbr-xml-daily.ru/daily_json.js")
            .send()
            .ok()?
            .json()
            .ok()?;
        let usd = v["Valute"]["USD"]["Value"].as_f64()?;
        let eur = v["Valute"]["EUR"]["Value"].as_f64()?;
        Some(format!(
            "Доллар: {usd:.2} рублей, Евро: {eur:.2} рублей, сэр."
        ))
    })();
    result.unwrap_or_else(|| "Не удалось получить курс валют, сэр.".into())
}

// ─────────────────────────── ИИ (Pollinations) ───────────────────────────

fn strip_markdown(text: &str) -> String {
    text.replace("**", "")
        .replace("__", "")
        .replace('`', "")
        .replace('#', "")
        .replace("* ", "• ")
        .trim()
        .to_string()
}

pub fn ask_ai(question: &str) -> String {
    ask_ai_with(question, &[], "pollinations", "http://localhost:11434", "llama3.1")
}

/// Вопрос к нейросети с учётом истории диалога. Поддерживает Pollinations и локальную Ollama.
pub fn ask_ai_with(
    question: &str,
    history: &[(String, String)],
    provider: &str,
    ollama_url: &str,
    ollama_model: &str,
) -> String {
    let client = match client(60) {
        Ok(c) => c,
        Err(_) => return "Не удалось связаться с нейросетью".into(),
    };
    let mut messages: Vec<Value> = vec![json!({
        "role": "system",
        "content": "Ты J.A.R.V.I.S. — вежливый и остроумный голосовой ассистент. Отвечай кратко (2-4 предложения), по-русски, обращайся к пользователю «сэр». Не используй markdown и списки."
    })];
    for (role, content) in history {
        messages.push(json!({ "role": role, "content": content }));
    }
    messages.push(json!({ "role": "user", "content": question }));
    let messages_value = Value::Array(messages);

    // Локальная Ollama (OpenAI-несовместимый, но простой /api/chat).
    if provider.eq_ignore_ascii_case("ollama") {
        let url = format!("{}/api/chat", ollama_url.trim_end_matches('/'));
        let body = json!({
            "model": ollama_model,
            "messages": messages_value,
            "stream": false
        });
        if let Ok(resp) = client.post(&url).json(&body).send() {
            if resp.status().is_success() {
                if let Ok(v) = resp.json::<Value>() {
                    if let Some(text) = v["message"]["content"].as_str() {
                        let clean = strip_markdown(text);
                        if !clean.is_empty() {
                            return clean;
                        }
                    }
                }
            }
        }
        return "Не удалось получить ответ от Ollama. Проверьте, что Ollama запущена и модель загружена.".into();
    }

    // Основной, OpenAI-совместимый эндпоинт Pollinations.
    let body = json!({ "model": "openai", "messages": messages_value, "private": true });
    if let Ok(resp) = client
        .post("https://text.pollinations.ai/openai")
        .json(&body)
        .send()
    {
        if resp.status().is_success() {
            if let Ok(v) = resp.json::<Value>() {
                if let Some(text) = v["choices"][0]["message"]["content"].as_str() {
                    let clean = strip_markdown(text);
                    if !clean.is_empty() {
                        return clean;
                    }
                }
            }
        }
    }

    // Резервный вариант — простой POST на корень API.
    let fallback_body = json!({ "messages": messages_value });
    if let Ok(resp) = client
        .post("https://text.pollinations.ai/")
        .json(&fallback_body)
        .send()
    {
        if resp.status().is_success() {
            if let Ok(text) = resp.text() {
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    if let Some(content) = v["choices"][0]["message"]["content"].as_str() {
                        let clean = strip_markdown(content);
                        if !clean.is_empty() {
                            return clean;
                        }
                    }
                }
                let clean = strip_markdown(&text);
                if !clean.is_empty() && !clean.starts_with('{') {
                    return clean;
                }
            }
        }
    }

    "Не удалось связаться с нейросетью".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn city_candidates_handles_prepositional_case() {
        assert_eq!(city_candidates("москве")[0], "Москва");
        assert!(city_candidates("балашов").contains(&"Балашов".to_string()));
        assert!(city_candidates("питере").contains(&"Санкт-Петербург".to_string()));
    }

    #[test]
    fn weather_codes_have_descriptions() {
        assert_eq!(weather_description(0), "ясно");
        assert_eq!(weather_description(95), "гроза");
    }
}
