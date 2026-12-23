//! Audio fingerprints (Chromaprint algorithm, pure Rust) and AcoustID lookups: identifies a recording from its sound,
//! independent of file names and tags.
use crate::audio;
use crate::covers;
use anyhow::{anyhow, bail, Result};
use base64::Engine;
use rusty_chromaprint::{Configuration, FingerprintCompressor, Fingerprinter};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Compressed, URL-safe fingerprint of the first two minutes (what AcoustID expects) and the sample count.
pub fn fingerprint(path: &Path) -> Result<String> {
    let d = audio::decode_file(path, Some(120.0), None)?;
    if d.data.len() < d.sample_rate as usize * d.channels * 5 {
        bail!("πολύ μικρό αρχείο για αναγνώριση");
    }
    let samples: Vec<i16> = d.data.iter().map(|&v| (v.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
    let cfg = Configuration::preset_test2();
    let mut fp = Fingerprinter::new(&cfg);
    fp.start(d.sample_rate, d.channels as u32).map_err(|e| anyhow!("fingerprint: {e:?}"))?;
    for chunk in samples.chunks(1 << 16) {
        fp.consume(chunk);
    }
    fp.finish();
    let raw = fp.fingerprint();
    if raw.is_empty() {
        bail!("δεν βγήκε fingerprint");
    }
    let bytes = FingerprintCompressor::from(&cfg).compress(raw);
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AcMatch {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub score: f64,
}

/// Chooses the best recording from an AcoustID answer. `want_title` (the current title tag) helps to pick the right
/// recording when AcoustID knows several for the same sound (remixes, edits).
pub fn pick(j: &serde_json::Value, want_title: &str, min_score: f64) -> Option<AcMatch> {
    pick_explain(j, want_title, min_score).ok()
}

/// Like `pick`, but says WHY nothing was chosen.
pub fn pick_explain(j: &serde_json::Value, want_title: &str, min_score: f64) -> std::result::Result<AcMatch, String> {
    let Some(arr) = j["results"].as_array() else { return Err("δεν υπάρχει στη βάση του AcoustID".into()) };
    let mut results: Vec<&serde_json::Value> = arr.iter().collect();
    results.sort_by(|a, b| b["score"].as_f64().unwrap_or(0.0).partial_cmp(&a["score"].as_f64().unwrap_or(0.0)).unwrap());
    let Some(best) = results.first() else { return Err("δεν υπάρχει στη βάση του AcoustID".into()) };
    let score = best["score"].as_f64().unwrap_or(0.0);
    if score < min_score {
        return Err(format!("χαμηλή βεβαιότητα ({:.0}% < {:.0}%)", score * 100.0, min_score * 100.0));
    }
    let mut cands: Vec<AcMatch> = vec![];
    for r in best["recordings"].as_array().into_iter().flatten() {
        let title = r["title"].as_str().unwrap_or("").trim().to_string();
        let artists: Vec<String> = r["artists"].as_array().map(|a| a.iter().map(|x| format!("{}{}", x["name"].as_str().unwrap_or(""), x["joinphrase"].as_str().unwrap_or(""))).collect()).unwrap_or_default();
        let artist = artists.concat().trim().to_string();
        if title.is_empty() || artist.is_empty() {
            continue;
        }
        let album = r["releasegroups"].as_array().and_then(|g| g.iter().find(|x| x["type"].as_str() == Some("Album")).or_else(|| g.first())).and_then(|x| x["title"].as_str()).map(|s| s.to_string());
        cands.push(AcMatch { artist, title, album, score });
    }
    if cands.is_empty() {
        return Err("ο ήχος είναι γνωστός αλλά χωρίς καταχωρημένη ηχογράφηση".into());
    }
    if want_title.trim().is_empty() {
        // no title to compare with: accept only when every candidate names the same artist
        let first = cands[0].clone();
        if cands.iter().all(|c| covers::similarity(&c.artist, &first.artist) >= 0.9) {
            return Ok(first);
        }
        return Err("πολλές διαφορετικές ηχογραφήσεις και κανένας τίτλος στο tag για επιλογή".into());
    }
    // compare against the tag title as is, without numbering ("01-07 Parksong"), and against each part of
    // "Title - Artist" / "Artist - Title" (tags often carry the whole file name)
    let mut variants: Vec<String> = vec![want_title.trim().to_string()];
    let stripped = crate::textfix::strip_leading_numbering(want_title.trim());
    variants.push(stripped.clone());
    for part in stripped.split(" - ") {
        let p = crate::textfix::strip_leading_numbering(part.trim());
        if !p.trim().is_empty() {
            variants.push(p.trim().to_string());
        }
    }
    let sim = |c: &AcMatch| variants.iter().map(|v| covers::similarity(v, &c.title)).fold(0.0f32, f32::max);
    let best_c = cands.iter().map(|c| (sim(c), c)).max_by(|a, b| a.0.partial_cmp(&b.0).unwrap()).unwrap();
    if best_c.0 >= 0.7 {
        return Ok(best_c.1.clone());
    }
    // the tag title does not help (junk / other language): a high-confidence answer is accepted when every
    // recording AcoustID knows for this sound names the same artist
    let first = cands[0].clone();
    if score >= 0.9 && cands.iter().all(|c| covers::similarity(&c.artist, &first.artist) >= 0.9) {
        return Ok(first);
    }
    Err(format!("ο τίτλος του AcoustID («{}») δεν μοιάζει με το tag («{}») και οι ηχογραφήσεις διαφέρουν", best_c.1.title, want_title))
}

pub fn lookup(key: &str, fp: &str, duration: f64) -> Result<serde_json::Value> {
    covers::throttle("api.acoustid.org", 400);
    let dur = format!("{}", duration.round() as u64);
    let r = ureq::post("https://api.acoustid.org/v2/lookup")
        .set("User-Agent", covers::UA)
        .timeout(std::time::Duration::from_secs(30))
        .send_form(&[("client", key), ("meta", "recordings releasegroups"), ("duration", &dur), ("fingerprint", fp), ("format", "json")]);
    let resp = match r {
        Ok(r) => r,
        Err(ureq::Error::Status(code, resp)) => {
            // the API answers errors with a JSON body: show its real message and code
            let v: serde_json::Value = resp.into_json().unwrap_or_default();
            let ec = v["error"]["code"].as_i64().unwrap_or(0);
            let msg = v["error"]["message"].as_str().unwrap_or("χωρίς μήνυμα");
            bail!("AcoustID απέρριψε το αίτημα (HTTP {code}, κωδικός {ec}): {msg}");
        }
        Err(e) => bail!("AcoustID: δεν έγινε σύνδεση με το api.acoustid.org — {e} (έλεγξε internet / firewall / antivirus / proxy)"),
    };
    let v: serde_json::Value = resp.into_json().map_err(|e| anyhow!("AcoustID: μη αναγνώσιμη απάντηση — {e}"))?;
    if v["status"].as_str() != Some("ok") {
        bail!("AcoustID (κωδικός {}): {}", v["error"]["code"].as_i64().unwrap_or(0), v["error"]["message"].as_str().unwrap_or("άγνωστο σφάλμα"));
    }
    Ok(v)
}

/// Settings "test" button: does the connection work and does AcoustID accept the key?
pub fn selftest(key: &str) -> String {
    if key.trim().is_empty() {
        return "✘ Δεν έχει οριστεί API key.".into();
    }
    match lookup(key.trim(), "AQAAAA", 120.0) {
        Ok(_) => "✔ Η σύνδεση και το κλειδί λειτουργούν.".into(),
        Err(e) => {
            let m = format!("{e:#}");
            if m.contains("κωδικός 3") || m.to_lowercase().contains("invalid fingerprint") {
                "✔ Η σύνδεση και το κλειδί λειτουργούν (το δοκιμαστικό αποτύπωμα απορρίφθηκε όπως αναμενόταν).".into()
            } else if m.contains("κωδικός 4") || m.to_lowercase().contains("invalid api key") {
                format!("✘ Το AcoustID δεν δέχεται το API key. {m}")
            } else {
                format!("✘ {m}")
            }
        }
    }
}

/// Raw AcoustID answer for a file (cached per file, so repeated runs are free).
pub fn identify_raw(path: &Path, key: &str, duration: f64) -> Result<serde_json::Value> {
    let stamp = crate::db::stamp(path);
    let ck = "acoustid-1";
    if let Some(v) = stamp.and_then(|(sz, mt)| crate::db::kv_get(ck, path, sz, mt)).and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok()) {
        return Ok(v);
    }
    if key.trim().is_empty() {
        bail!("λείπει το AcoustID API key (Ρυθμίσεις)");
    }
    let fp = fingerprint(path)?;
    let v = lookup(key.trim(), &fp, duration)?;
    if let (Some((sz, mt)), Ok(j)) = (stamp, serde_json::to_string(&v)) {
        crate::db::kv_put(ck, path, sz, mt, &j);
    }
    Ok(v)
}

/// Fingerprints the file and asks AcoustID, choosing the recording that fits the current title tag.
pub fn identify(path: &Path, key: &str, duration: f64, want_title: &str) -> Result<Option<AcMatch>> {
    let raw = identify_raw(path, key, duration)?;
    Ok(pick(&raw, want_title, 0.85))
}

/// What AcoustID says this sound is, WITHOUT looking at the file's own tags (used by the duplicate finder, where
/// the tags are often exactly what is wrong).
#[derive(Clone, Debug, PartialEq)]
pub struct Recognised {
    pub label: String,
    /// MusicBrainz recording ids of the best result; two files are "the same recording" when these sets intersect
    pub ids: Vec<String>,
    pub score: f64,
}

pub fn recognise(j: &serde_json::Value, min_score: f64) -> Option<Recognised> {
    let mut results: Vec<&serde_json::Value> = j["results"].as_array()?.iter().collect();
    results.sort_by(|a, b| b["score"].as_f64().unwrap_or(0.0).partial_cmp(&a["score"].as_f64().unwrap_or(0.0)).unwrap());
    let best = results.first()?;
    let score = best["score"].as_f64().unwrap_or(0.0);
    if score < min_score {
        return None;
    }
    let mut ids = vec![];
    let mut label = String::new();
    for r in best["recordings"].as_array().into_iter().flatten() {
        if let Some(id) = r["id"].as_str() {
            ids.push(id.to_string());
        }
        let title = r["title"].as_str().unwrap_or("").trim();
        let artist: String = r["artists"].as_array().map(|a| a.iter().map(|x| format!("{}{}", x["name"].as_str().unwrap_or(""), x["joinphrase"].as_str().unwrap_or(""))).collect::<String>()).unwrap_or_default();
        if label.is_empty() && !title.is_empty() {
            label = if artist.trim().is_empty() { title.to_string() } else { format!("{} — {}", artist.trim(), title) };
        }
    }
    if ids.is_empty() {
        // known sound but no recording attached: the AcoustID track id still identifies it
        if let Some(id) = best["id"].as_str() {
            ids.push(format!("track:{id}"));
        }
        if label.is_empty() {
            label = "γνωστός ήχος χωρίς καταχώρηση ηχογράφησης".into();
        }
    }
    if ids.is_empty() {
        return None;
    }
    Some(Recognised { label, ids, score })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn recognise_ignores_tags() {
        let j = json!({"status":"ok","results":[{"id":"t1","score":0.93,"recordings":[
            {"id":"rec-1","title":"Ball of Fire","artists":[{"name":"Dennis Alcapone"}]},
            {"id":"rec-2","title":"Ball of Fire (Version)","artists":[{"name":"Dennis Alcapone"}]}]},
            {"id":"t2","score":0.4,"recordings":[{"id":"x","title":"Other","artists":[{"name":"Z"}]}]}]});
        let r = recognise(&j, 0.5).unwrap();
        assert_eq!(r.ids, vec!["rec-1", "rec-2"]);
        assert_eq!(r.label, "Dennis Alcapone — Ball of Fire");
        assert!(recognise(&j, 0.95).is_none());
        assert!(recognise(&json!({"status":"ok","results":[]}), 0.5).is_none());
        let t = json!({"results":[{"id":"t9","score":0.9}]});
        assert_eq!(recognise(&t, 0.5).unwrap().ids, vec!["track:t9"]);
    }

    #[test]
    fn picks_matching_recording() {
        let j = json!({"results":[{"score":0.97,"recordings":[
            {"title":"Ball of Fire (Remix)","artists":[{"name":"Remixer"}]},
            {"title":"Ball of Fire","artists":[{"name":"Dennis Alcapone","joinphrase":" & "},{"name":"Friend"}],"releasegroups":[{"title":"Studio One","type":"Album"}]}]}]});
        let m = pick(&j, "Ball of Fire", 0.85).unwrap();
        assert_eq!(m.artist, "Dennis Alcapone & Friend");
        assert_eq!(m.album.as_deref(), Some("Studio One"));
        assert!(pick(&j, "Ball of Fire", 0.99).is_none());
        // no title tag + disagreeing artists → no guess
        assert!(pick(&j, "", 0.85).is_none());
    }

    #[test]
    fn fingerprint_of_tone_is_stable() {
        let dir = std::env::temp_dir().join(format!("tideup-fp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.wav");
        {
            let sr = 44100u32;
            let n = sr as usize * 12;
            let mut data = Vec::with_capacity(n * 4);
            for i in 0..n {
                let t = i as f32 / sr as f32;
                let v = ((t * 440.0 * std::f32::consts::TAU).sin() * 0.4 + (t * 997.0 * t.sqrt() * std::f32::consts::TAU).sin() * 0.3) * 32000.0;
                let b = (v as i16).to_le_bytes();
                data.extend([b[0], b[1], b[0], b[1]]);
            }
            let mut f = Vec::new();
            f.extend(b"RIFF");
            f.extend((36 + data.len() as u32).to_le_bytes());
            f.extend(b"WAVEfmt ");
            f.extend(16u32.to_le_bytes());
            f.extend(1u16.to_le_bytes());
            f.extend(2u16.to_le_bytes());
            f.extend(sr.to_le_bytes());
            f.extend((sr * 4).to_le_bytes());
            f.extend(4u16.to_le_bytes());
            f.extend(16u16.to_le_bytes());
            f.extend(b"data");
            f.extend((data.len() as u32).to_le_bytes());
            f.extend(data);
            std::fs::write(&p, f).unwrap();
        }
        let a = fingerprint(&p).unwrap();
        let b = fingerprint(&p).unwrap();
        assert_eq!(a, b);
        assert!(a.len() > 20);
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod explain_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn reasons() {
        let none = json!({"status":"ok","results":[]});
        assert!(pick_explain(&none, "x", 0.85).unwrap_err().contains("δεν υπάρχει"));
        let low = json!({"results":[{"score":0.5,"recordings":[{"id":"1","title":"A","artists":[{"name":"B"}]}]}]});
        assert!(pick_explain(&low, "A", 0.85).unwrap_err().contains("χαμηλή"));
        let ok = json!({"results":[{"score":0.95,"recordings":[{"id":"1","title":"Parksong","artists":[{"name":"Chillhop"}]}]}]});
        assert!(pick_explain(&ok, "Parksong", 0.85).is_ok());
        // file-name style tags
        assert!(pick_explain(&ok, "01-07 Parksong - Chillhop Music", 0.85).is_ok());
        assert!(pick_explain(&ok, "Chillhop - 12 Parksong", 0.85).is_ok());
        // junk title but one clear artist and high confidence: accepted
        assert!(pick_explain(&ok, "Totally Different", 0.85).is_ok());
        // junk title and the AcoustID candidates disagree on the artist: refused
        let mixed = json!({"results":[{"score":0.95,"recordings":[{"id":"1","title":"A","artists":[{"name":"X"}]},{"id":"2","title":"B","artists":[{"name":"Y"}]}]}]});
        assert!(pick_explain(&mixed, "Totally Different", 0.85).unwrap_err().contains("διαφέρουν"));
        // medium confidence + junk title: refused
        let med = json!({"results":[{"score":0.87,"recordings":[{"id":"1","title":"A","artists":[{"name":"X"}]}]}]});
        assert!(pick_explain(&med, "Totally Different", 0.85).is_err());
        let norec = json!({"results":[{"score":0.95,"id":"t"}]});
        assert!(pick_explain(&norec, "A", 0.85).unwrap_err().contains("χωρίς καταχωρημένη"));
    }
}
