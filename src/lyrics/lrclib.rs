//! LRCLIB (lrclib.net): synced lyrics by title, artist and duration. Only these three leave the machine.
use std::time::Duration;

const API: &str = "https://lrclib.net/api";

/// A `get` reply's synced lyrics (null when LRCLIB only has plain words).
fn synced(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    Some(v["syncedLyrics"].as_str()?.to_string())
}

/// A `search` reply's first result within 3 s of `duration` that has synced lyrics.
fn pick(json: &str, duration: f64) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.as_array()?.iter().find_map(|r| {
        let close = (r["duration"].as_f64()? - duration).abs() <= 3.0;
        close.then(|| r["syncedLyrics"].as_str().map(str::to_string)).flatten()
    })
}

/// Synced lyrics for a song: `Ok(None)` when LRCLIB has none, `Err` when it couldn't be asked (offline, timeout).
pub fn fetch(title: &str, artist: Option<&str>, duration: f64) -> anyhow::Result<Option<String>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .user_agent("spindle/0.1")
        .http_status_as_error(false)
        .build()
        .into();
    let secs = duration.round().to_string();
    let request = match artist {
        Some(a) => agent.get(format!("{API}/get")).query("track_name", title).query("artist_name", a).query("duration", &secs),
        None => agent.get(format!("{API}/search")).query("track_name", title),
    };
    let mut reply = request.call()?;
    match reply.status().as_u16() {
        404 => Ok(None),
        200 => {
            let body = reply.body_mut().read_to_string()?;
            Ok(if artist.is_some() { synced(&body) } else { pick(&body, duration) })
        }
        code => anyhow::bail!("lrclib answered {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_reply_gives_synced_lyrics_or_none() {
        assert_eq!(synced(r#"{"id":1,"syncedLyrics":"[00:01.00]a","plainLyrics":"a"}"#), Some("[00:01.00]a".into()));
        assert_eq!(synced(r#"{"id":1,"syncedLyrics":null,"plainLyrics":"a"}"#), None, "plain lyrics have no times");
        assert_eq!(synced("not json"), None);
    }

    #[test]
    fn search_takes_the_first_synced_result_within_3_s() {
        let reply = r#"[
            {"duration": 190.0, "syncedLyrics": "far"},
            {"duration": 201.5, "syncedLyrics": null},
            {"duration": 202.9, "syncedLyrics": "close"},
            {"duration": 200.0, "syncedLyrics": "exact but later"}
        ]"#;
        assert_eq!(pick(reply, 200.0), Some("close".into()));
        assert_eq!(pick(reply, 100.0), None);
        assert_eq!(pick("[]", 200.0), None);
    }
}
