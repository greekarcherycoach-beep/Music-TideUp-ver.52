//! Genre cross-check. MAEST only *listens* to the audio and often confuses neighbouring styles. Here its guess is
//! compared with what Discogs (release styles) and MusicBrainz (community tags) say about the same track, and with
//! the other tracks of the same album / artist. Nothing is written here: the result is a [`Verdict`] that the
//! analysis tab shows and writes (or lists for confirmation).
use crate::analysis::maest::Top;
use crate::model::Track;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct VerifyOptions {
    /// ask Discogs (styles of the release)
    pub discogs: bool,
    /// ask MusicBrainz (community tags) for tracks Discogs did not settle
    pub musicbrainz: bool,
    /// fix outliers using the other tracks of the same album
    pub album: bool,
    /// resolve undecided tracks using the other tracks of the same artist
    pub artist: bool,
    /// only genres/styles that already exist in the library (used by at least `restrict_min` files)
    pub restrict: bool,
    pub restrict_min: usize,
    /// percent: MAEST this sure wins against a database that disagrees (or goes to the review list)
    pub trust: f32,
    /// percent: without any database answer MAEST must be at least this sure, otherwise the track is only listed
    pub min_conf: f32,
    /// run the cross-check automatically when the analysis finishes
    pub auto: bool,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self { discogs: true, musicbrainz: true, album: true, artist: true, restrict: false, restrict_min: 5, trust: 60.0, min_conf: 20.0, auto: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Status {
    /// MAEST and a database agree
    #[default]
    Agreed,
    /// MAEST was unsure, the database decided
    Database,
    /// no database knows the track, MAEST is sure enough
    Maest,
    /// fixed using the other tracks of the album / artist
    Album,
    /// chosen by the user
    Manual,
    /// not decided: nothing is written for the genre
    Review,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Agreed => "✔ συμφωνία",
            Status::Database => "Βάση δεδομένων",
            Status::Maest => "MAEST μόνο",
            Status::Album => "Συνέπεια άλμπουμ",
            Status::Manual => "Χειροκίνητο",
            Status::Review => "⚠ προς έλεγχο",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Verdict {
    pub status: Status,
    /// what would be written (best first); scores are 0..1 for the threshold of the tag builder
    pub labels: Vec<Top>,
    pub conf: f32,
    /// the database answers, for display ("Electronic / House (Discogs)")
    pub db: Vec<String>,
    pub note: String,
}

// ---------------------------------------------------------------------------------------------------------------
// names

pub fn norm(s: &str) -> String {
    let t: String = s.to_lowercase().replace('&', "and").chars().filter(|c| c.is_alphanumeric()).collect();
    match t.as_str() {
        "drumandbass" | "dnb" | "drumnbass" => "drumnbass".into(),
        "randb" | "rnb" | "rb" | "rhythmandblues" => "rnb".into(),
        "rockandroll" | "rocknroll" => "rocknroll".into(),
        "altrock" => "alternativerock".into(),
        "hiphoprap" | "rap" => "hiphop".into(),
        _ => t,
    }
}

fn parent_of(label: &str) -> &str {
    label.split("---").next().unwrap_or(label)
}
fn style_of(label: &str) -> &str {
    label.split_once("---").map(|x| x.1).unwrap_or(label)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ev {
    pub label: String,
    /// the style name belongs to exactly one MAEST label (or the source named the parent genre too)
    pub unique: bool,
}

/// MAEST labels indexed by normalised style and genre names.
pub struct LabelIndex {
    by_style: HashMap<String, Vec<String>>,
    parents: HashMap<String, String>,
}

impl LabelIndex {
    pub fn new(labels: &[String]) -> Self {
        let mut by_style: HashMap<String, Vec<String>> = HashMap::new();
        let mut parents = HashMap::new();
        for l in labels.iter().filter(|l| !l.is_empty()) {
            by_style.entry(norm(style_of(l))).or_default().push(l.clone());
            parents.insert(norm(parent_of(l)), parent_of(l).to_string());
        }
        LabelIndex { by_style, parents }
    }

    /// Maps free names (Discogs styles / MusicBrainz tags) to MAEST labels and parent genres.
    pub fn map(&self, names: &[String], hint_parents: &[String]) -> (Vec<Ev>, Vec<String>) {
        let mut evs: Vec<Ev> = vec![];
        let mut parents: Vec<String> = vec![];
        let mut hint: HashSet<String> = hint_parents.iter().map(|p| norm(p)).collect();
        for n in names {
            if let Some(p) = self.parents.get(&norm(n)) {
                if !parents.contains(p) {
                    parents.push(p.clone());
                }
                hint.insert(norm(p));
            }
        }
        for n in names {
            let Some(c) = self.by_style.get(&norm(n)) else { continue };
            let narrowed: Vec<&String> = if hint.is_empty() { vec![] } else { c.iter().filter(|l| hint.contains(&norm(parent_of(l)))).collect() };
            let (pick, unique): (Vec<&String>, bool) = if !narrowed.is_empty() {
                (narrowed.clone(), narrowed.len() == 1 || true)
            } else {
                (c.iter().collect(), c.len() == 1)
            };
            for l in pick {
                if !evs.iter().any(|e| &e.label == l) {
                    evs.push(Ev { label: l.clone(), unique });
                }
            }
        }
        for e in &evs {
            let p = parent_of(&e.label).to_string();
            if !parents.contains(&p) && e.unique {
                parents.push(p);
            }
        }
        (evs, parents)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// parsing of the web answers

fn clean_name(s: &str) -> String {
    let re = regex::Regex::new(r"\s*[\(\[].*?[\)\]]").unwrap();
    norm(&re.replace_all(s, ""))
}

fn similar(a: &str, b: &str) -> bool {
    let (a, b) = (clean_name(a), clean_name(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    if a.len().min(b.len()) >= 5 && (a.contains(&b) || b.contains(&a)) {
        return true;
    }
    strsim::jaro_winkler(&a, &b) >= 0.92
}

pub fn is_various(s: &str) -> bool {
    let n = norm(s);
    n.is_empty() || n.starts_with("various") || n == "va" || n == "unknown" || n == "αγνωστο" || n.starts_with("διαφορ")
}

/// Styles and genres of the Discogs search results that really are the wanted release (or artist, for track queries).
pub fn discogs_parse(j: &serde_json::Value, artist: &str, album: Option<&str>) -> (Vec<String>, Vec<String>) {
    let mut accepted = 0usize;
    let mut styles: Vec<(String, usize)> = vec![];
    let mut genres: Vec<String> = vec![];
    for r in j["results"].as_array().into_iter().flatten().take(10) {
        let title = r["title"].as_str().unwrap_or("");
        let (a, b) = title.split_once(" - ").unwrap_or(("", title));
        if !is_various(artist) && !similar(a, artist) {
            continue;
        }
        if let Some(al) = album {
            if !similar(b, al) {
                continue;
            }
        }
        accepted += 1;
        if accepted > 4 {
            break;
        }
        for s in r["style"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
            match styles.iter_mut().find(|(n, _)| n == s) {
                Some(e) => e.1 += 1,
                None => styles.push((s.to_string(), 1)),
            }
        }
        for g in r["genre"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) {
            if !genres.iter().any(|x| x == g) {
                genres.push(g.to_string());
            }
        }
    }
    let need = if accepted >= 3 { (accepted + 1) / 2 } else { 1 };
    styles.retain(|(_, c)| *c >= need);
    styles.sort_by(|a, b| b.1.cmp(&a.1));
    (styles.into_iter().map(|x| x.0).collect(), genres)
}

/// Tag / genre names of a MusicBrainz recording (lookup answer or the best search result).
pub fn mb_names(r: &serde_json::Value) -> Vec<String> {
    let mut v: Vec<(String, i64)> = vec![];
    for key in ["genres", "tags"] {
        for t in r[key].as_array().into_iter().flatten() {
            let (n, c) = (t["name"].as_str().unwrap_or("").trim(), t["count"].as_i64().unwrap_or(1));
            if !n.is_empty() && c >= 1 && !v.iter().any(|(x, _)| x == n) {
                v.push((n.to_string(), c));
            }
        }
    }
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v.into_iter().take(14).map(|x| x.0).collect()
}

fn mb_search_pick(j: &serde_json::Value, artist: &str, title: &str) -> Option<serde_json::Value> {
    for r in j["recordings"].as_array()? {
        if r["score"].as_i64().unwrap_or(0) < 90 || !similar(r["title"].as_str().unwrap_or(""), title) {
            continue;
        }
        let credit: String = r["artist-credit"].as_array().map(|a| a.iter().map(|x| x["name"].as_str().unwrap_or("")).collect::<Vec<_>>().join(" ")).unwrap_or_default();
        if is_various(artist) || similar(&credit, artist) || credit.to_lowercase().contains(&artist.to_lowercase()) {
            return Some(r.clone());
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------------------------
// decision

#[derive(Default, Clone, Debug)]
pub struct Evidence {
    pub discogs: Vec<Ev>,
    pub discogs_parents: Vec<String>,
    pub mb: Vec<Ev>,
    pub mb_parents: Vec<String>,
    pub notes: Vec<String>,
}

impl Evidence {
    fn has_styles(&self) -> bool {
        !self.discogs.is_empty() || !self.mb.is_empty()
    }
    fn parents(&self) -> HashSet<String> {
        self.discogs_parents.iter().chain(self.mb_parents.iter()).map(|p| norm(p)).collect()
    }
    fn support(&self, l: &str) -> (bool, bool) {
        (self.discogs.iter().any(|e| e.label == l), self.mb.iter().any(|e| e.label == l))
    }
    fn display(&self) -> Vec<String> {
        let f = |l: &str| l.replace("---", " / ");
        let mut v: Vec<String> = self.discogs.iter().map(|e| format!("{} (Discogs)", f(&e.label))).collect();
        v.extend(self.mb.iter().map(|e| format!("{} (MusicBrainz)", f(&e.label))));
        for p in &self.discogs_parents {
            if !self.discogs.iter().any(|e| parent_of(&e.label) == p) {
                v.push(format!("{p} (Discogs)"));
            }
        }
        for p in &self.mb_parents {
            if !self.mb.iter().any(|e| parent_of(&e.label) == p) {
                v.push(format!("{p} (MusicBrainz)"));
            }
        }
        v
    }
}

/// Combines the MAEST guess with the database evidence. `trust` and `min_conf` are 0..1.
pub fn decide(top: &[Top], ev: &Evidence, trust: f32, min_conf: f32) -> Verdict {
    let db = ev.display();
    let note0 = ev.notes.join("; ");
    let mk = |status: Status, labels: Vec<Top>, conf: f32, note: &str| Verdict {
        status,
        labels,
        conf: conf.clamp(0.0, 1.0),
        db: db.clone(),
        note: if note0.is_empty() { note.to_string() } else if note.is_empty() { note0.clone() } else { format!("{note} · {note0}") },
    };
    let Some(t1) = top.first() else {
        return mk(Status::Review, vec![], 0.0, "το MAEST δεν έδωσε πρόταση");
    };
    let p1 = t1.score;
    let pm: HashMap<&str, f32> = top.iter().map(|t| (t.label.as_str(), t.score)).collect();
    let parents = ev.parents();

    // all candidates with their combined score
    let mut names: Vec<String> = top.iter().map(|t| t.label.clone()).collect();
    for e in ev.discogs.iter().chain(ev.mb.iter()) {
        if !names.contains(&e.label) {
            names.push(e.label.clone());
        }
    }
    let mut cand: Vec<(String, f32, f32)> = names
        .into_iter()
        .map(|l| {
            let p = pm.get(l.as_str()).copied().unwrap_or(0.0);
            let (d, m) = ev.support(&l);
            let mut b = 0.0;
            if d {
                b += 0.45;
            }
            if m {
                b += 0.30;
            }
            if !d && !m && parents.contains(&norm(parent_of(&l))) {
                b += 0.10;
            }
            (l.clone(), p, (p + b).min(1.0))
        })
        .collect();
    cand.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    let as_tops = |v: Vec<&(String, f32, f32)>| -> Vec<Top> { v.into_iter().map(|c| Top { label: c.0.clone(), score: c.2 }).collect() };

    // 1. MAEST (one of its first three) is confirmed by a database style
    let confirmed = top.iter().take(3).filter(|t| t.score >= 0.08 && { let (d, m) = ev.support(&t.label); d || m }).max_by(|a, b| a.score.partial_cmp(&b.score).unwrap());
    if let Some(c) = confirmed {
        let (d, m) = ev.support(&c.label);
        let sel: Vec<&(String, f32, f32)> = cand.iter().filter(|x| { let (d, m) = ev.support(&x.0); d || m || x.1 >= 0.15 }).take(5).collect();
        let conf = 0.70 + 0.30 * c.score + if d && m { 0.05 } else { 0.0 };
        return mk(Status::Agreed, as_tops(sel), conf, "");
    }
    // 2. databases know styles, none of them is among MAEST's first three
    if ev.has_styles() {
        if p1 >= trust {
            if parents.is_empty() || parents.contains(&norm(parent_of(&t1.label))) {
                let sel: Vec<&(String, f32, f32)> = cand.iter().filter(|x| x.1 >= 0.15).take(3).collect();
                return mk(Status::Agreed, as_tops(sel), 0.55 + 0.4 * p1, "το γενικό είδος συμφωνεί");
            }
            return mk(Status::Review, as_tops(cand.iter().take(5).collect()), p1, "το MAEST είναι σίγουρο αλλά διαφωνεί με τις βάσεις");
        }
        let eligible: Vec<&(String, f32, f32)> = cand
            .iter()
            .filter(|x| {
                let (d, m) = ev.support(&x.0);
                (d || m) && ev.discogs.iter().chain(ev.mb.iter()).any(|e| e.label == x.0 && (e.unique || parents.contains(&norm(parent_of(&x.0)))))
            })
            .take(3)
            .collect();
        if !eligible.is_empty() {
            let both = ev.support(&eligible[0].0) == (true, true);
            return mk(Status::Database, as_tops(eligible), if both { 0.80 } else { 0.62 }, "το MAEST δεν ήταν σίγουρο");
        }
    }
    // 3. only the parent genre is known
    if !parents.is_empty() {
        let sel: Vec<&(String, f32, f32)> = cand.iter().filter(|x| x.1 >= 0.04 && parents.contains(&norm(parent_of(&x.0)))).take(3).collect();
        if !sel.is_empty() {
            return mk(Status::Agreed, as_tops(sel), 0.5 + 0.4 * p1, "συμφωνεί μόνο το γενικό είδος");
        }
        return mk(Status::Review, as_tops(cand.iter().take(5).collect()), p1, "το MAEST διαφωνεί με το γενικό είδος των βάσεων");
    }
    // 4. nobody else knows the track
    if p1 >= min_conf {
        let sel: Vec<&(String, f32, f32)> = cand.iter().take(5).collect();
        return mk(Status::Maest, as_tops(sel), p1, "καμία βάση δεν γνωρίζει το κομμάτι");
    }
    mk(Status::Review, as_tops(cand.iter().take(5).collect()), p1, "χαμηλή βεβαιότητα και καμία βάση δεν γνωρίζει το κομμάτι")
}

// ---------------------------------------------------------------------------------------------------------------
// restriction to the genres of the library

/// Normalised genre / style names used by at least `min` files of the library.
pub fn allowed_from_library(tracks: &[Track], min: usize) -> HashSet<String> {
    let mut n: HashMap<String, usize> = HashMap::new();
    for t in tracks {
        let mut seen: HashSet<String> = HashSet::new();
        for g in &t.genres {
            seen.insert(norm(g));
            for part in g.split(" - ").flat_map(|x| x.split(" / ")).flat_map(|x| x.split("---")) {
                seen.insert(norm(part));
            }
        }
        for s in seen {
            *n.entry(s).or_default() += 1;
        }
    }
    n.into_iter().filter(|(k, c)| !k.is_empty() && *c >= min.max(1)).map(|x| x.0).collect()
}

pub fn label_allowed(label: &str, allowed: &HashSet<String>) -> bool {
    allowed.contains(&norm(style_of(label))) || allowed.contains(&norm(parent_of(label))) || allowed.contains(&norm(&label.replace("---", " ")))
}

// ---------------------------------------------------------------------------------------------------------------
// web lookups

pub struct Checker {
    pub idx: LabelIndex,
    pub discogs_token: String,
    pub acoustid_key: String,
    pub o: VerifyOptions,
    pub allowed: Option<HashSet<String>>,
    memo: Mutex<HashMap<String, (Vec<Ev>, Vec<String>, Option<String>)>>,
}

impl Checker {
    pub fn new(labels: &[String], discogs_token: &str, acoustid_key: &str, o: VerifyOptions, allowed: Option<HashSet<String>>) -> Self {
        Checker { idx: LabelIndex::new(labels), discogs_token: discogs_token.trim().into(), acoustid_key: acoustid_key.trim().into(), o, allowed, memo: Mutex::new(HashMap::new()) }
    }

    fn discogs(&self, t: &Track) -> (Vec<Ev>, Vec<String>, Option<String>) {
        let various_album = is_various(&t.albumartist) && !t.albumartist.trim().is_empty() || is_various(&t.artist);
        let album = t.album.trim();
        let by_album = !album.is_empty() && !various_album && !t.artist.trim().is_empty();
        let artist = if !t.albumartist.trim().is_empty() && !is_various(&t.albumartist) { t.albumartist.trim() } else { t.artist.trim() };
        let (key, url) = if by_album {
            (
                format!("a|{}|{}", norm(artist), clean_name(album)),
                format!("https://api.discogs.com/database/search?type=release&artist={}&release_title={}&per_page=10", crate::covers::enc(artist), crate::covers::enc(album)),
            )
        } else if !t.artist.trim().is_empty() && !t.title.trim().is_empty() && !is_various(&t.artist) {
            (
                format!("t|{}|{}", norm(&t.artist), clean_name(&t.title)),
                format!("https://api.discogs.com/database/search?type=release&artist={}&track={}&per_page=10", crate::covers::enc(t.artist.trim()), crate::covers::enc(t.title.trim())),
            )
        } else {
            return (vec![], vec![], Some("Discogs: λείπει καλλιτέχνης/άλμπουμ".into()));
        };
        if let Some(v) = self.memo.lock().unwrap().get(&key) {
            return v.clone();
        }
        let hdr = [("Authorization", format!("Discogs token={}", self.discogs_token))];
        let r = match crate::covers::get_json(&url, &hdr) {
            Ok(j) => {
                let (styles, genres) = discogs_parse(&j, artist, if by_album { Some(album) } else { None });
                if styles.is_empty() && genres.is_empty() {
                    (vec![], vec![], None)
                } else {
                    let (evs, parents) = self.idx.map(&styles, &genres);
                    let mut parents = parents;
                    for g in &genres {
                        if let Some(p) = self.idx.parents.get(&norm(g)) {
                            if !parents.contains(p) {
                                parents.push(p.clone());
                            }
                        }
                    }
                    (evs, parents, None)
                }
            }
            Err(e) => (vec![], vec![], Some(format!("Discogs: {e}"))),
        };
        if r.2.is_none() {
            self.memo.lock().unwrap().insert(key, r.clone());
        }
        r
    }

    fn musicbrainz(&self, t: &Track, path_raw: impl FnOnce() -> Option<String>) -> (Vec<Ev>, Vec<String>, Option<String>) {
        let q = |s: &str| s.replace('"', " ");
        let mut names: Vec<String> = vec![];
        let mut err = None;
        if !t.artist.trim().is_empty() && !t.title.trim().is_empty() && !is_various(&t.artist) {
            let query = format!("recording:\"{}\" AND artist:\"{}\"", q(t.title.trim()), q(t.artist.trim()));
            match crate::covers::get_json(&format!("https://musicbrainz.org/ws/2/recording/?query={}&fmt=json&limit=5", crate::covers::enc(&query)), &[]) {
                Ok(j) => {
                    if let Some(r) = mb_search_pick(&j, &t.artist, &t.title) {
                        names = mb_names(&r);
                    }
                }
                Err(e) => err = Some(format!("MusicBrainz: {e}")),
            }
        }
        if names.is_empty() {
            if let Some(id) = path_raw() {
                match crate::covers::get_json(&format!("https://musicbrainz.org/ws/2/recording/{id}?inc=genres+tags&fmt=json"), &[]) {
                    Ok(j) => names = mb_names(&j),
                    Err(e) => err = Some(format!("MusicBrainz: {e}")),
                }
            }
        }
        if names.is_empty() {
            return (vec![], vec![], err);
        }
        let (evs, parents) = self.idx.map(&names, &[]);
        (evs, parents, err)
    }

    /// Cross-checks one analysed track. Never fails: problems are reported in the verdict's note.
    pub fn verify(&self, t: &Track, a: &crate::analysis::Analysis) -> Verdict {
        let mut top: Vec<Top> = a.top.clone();
        let mut restricted_empty = false;
        let mut dropped = 0;
        if let Some(al) = &self.allowed {
            let f: Vec<Top> = top.iter().filter(|x| label_allowed(&x.label, al)).cloned().collect();
            if f.is_empty() {
                restricted_empty = !top.is_empty();
            } else {
                dropped = top.len() - f.len();
                top = f;
            }
        }
        let (trust, minc) = (self.o.trust / 100.0, self.o.min_conf / 100.0);
        let mut ev = Evidence::default();
        if self.o.discogs && !self.discogs_token.is_empty() {
            let (e, p, err) = self.discogs(t);
            ev.discogs = e;
            ev.discogs_parents = p;
            ev.notes.extend(err);
        }
        let mut v = decide(&top, &ev, trust, minc);
        if self.o.musicbrainz && v.status != Status::Agreed {
            let key = self.acoustid_key.clone();
            let (path, dur) = (t.path.clone(), t.duration);
            let (e, p, err) = self.musicbrainz(t, move || {
                if key.is_empty() {
                    return None;
                }
                let raw = crate::fingerprint::identify_raw(&path, &key, dur).ok()?;
                crate::fingerprint::recognise(&raw, 0.85)?.ids.into_iter().next()
            });
            if !e.is_empty() || !p.is_empty() || err.is_some() {
                ev.mb = e;
                ev.mb_parents = p;
                ev.notes.extend(err);
                v = decide(&top, &ev, trust, minc);
            }
        }
        if dropped > 0 {
            v.note = format!("{} · αγνοήθηκαν {dropped} είδη εκτός βιβλιοθήκης", v.note).trim_start_matches(" · ").to_string();
        }
        if restricted_empty && matches!(v.status, Status::Maest | Status::Database) && ev.discogs.is_empty() && ev.mb.is_empty() {
            v.status = Status::Review;
            v.note = format!("κανένα από τα είδη του MAEST δεν υπάρχει στη βιβλιοθήκη · {}", v.note);
        }
        v
    }
}

// ---------------------------------------------------------------------------------------------------------------
// album / artist consistency

struct Item {
    album_key: Option<String>,
    artist_key: String,
    top: Vec<Top>,
    v: Verdict,
}

pub fn album_key(t: &Track) -> Option<String> {
    let album = t.album.trim();
    let who = if !t.albumartist.trim().is_empty() { t.albumartist.as_str() } else { t.artist.as_str() };
    if album.is_empty() || is_various(who) || is_various(&t.artist) {
        return None;
    }
    Some(format!("{}|{}", norm(who), clean_name(album)))
}

fn artist_key(t: &Track) -> String {
    let first = t.artist.split(|c| c == ';' || c == ',' || c == '&').next().unwrap_or("");
    if is_various(first) {
        String::new()
    } else {
        norm(first)
    }
}

fn resolved(v: &Verdict) -> bool {
    matches!(v.status, Status::Agreed | Status::Database | Status::Manual) && !v.labels.is_empty()
}

/// Looks at one group: if most resolved members share a genre, undecided / unsure ones are moved to it when their own
/// MAEST list contains a label of that genre.
fn group_pass(items: &mut [Item], idxs: &[usize], min_n: usize, min_resolved: usize, only_review: bool, tag: &str) -> usize {
    if idxs.len() < min_n {
        return 0;
    }
    let res: Vec<&Item> = idxs.iter().map(|&i| &items[i]).filter(|it| resolved(&it.v)).collect();
    if res.len() < min_resolved {
        return 0;
    }
    let mut pc: HashMap<String, usize> = HashMap::new();
    let mut lc: HashMap<String, usize> = HashMap::new();
    for it in res.iter() {
        let l = &it.v.labels[0].label;
        *pc.entry(parent_of(l).to_string()).or_default() += 1;
        *lc.entry(l.clone()).or_default() += 1;
    }
    let nres = res.len();
    let n = nres as f32;
    drop(res);
    let (mp, mpc) = pc.iter().max_by_key(|x| (*x.1, x.0.clone())).map(|x| (x.0.clone(), *x.1)).unwrap();
    if (mpc as f32) / n < 0.6 {
        return 0;
    }
    let (ml, mlc) = lc.iter().max_by_key(|x| (*x.1, x.0.clone())).map(|x| (x.0.clone(), *x.1)).unwrap();
    let style_major = (mlc as f32) / n >= 0.6 && mlc >= 2;
    let mut changed = 0;
    for &i in idxs {
        let it = &mut items[i];
        let eligible = it.v.status == Status::Review || (!only_review && it.v.status == Status::Maest);
        if !eligible {
            continue;
        }
        let own = it.v.labels.first().map(|l| parent_of(&l.label).to_string());
        let pick: Option<Top> = if it.v.status == Status::Review && style_major && it.top.iter().any(|t| t.label == ml && t.score >= 0.03) {
            it.top.iter().find(|t| t.label == ml).cloned()
        } else if own.as_deref() != Some(mp.as_str()) || it.v.status == Status::Review {
            it.top.iter().filter(|t| parent_of(&t.label) == mp && t.score >= 0.03).max_by(|a, b| a.score.partial_cmp(&b.score).unwrap()).cloned()
        } else {
            None
        };
        if let Some(p) = pick {
            it.v.labels = vec![Top { label: p.label.clone(), score: (p.score + 0.35).min(1.0) }];
            it.v.status = Status::Album;
            it.v.conf = 0.65;
            it.v.note = format!("{tag}: {mpc} από {nres} κομμάτια είναι {mp}");
            changed += 1;
        }
    }
    changed
}

/// Applies the album / artist consistency to the verdicts of a run. Returns the number of changed tracks.
pub fn consistency(entries: &mut [(&Track, &mut crate::analysis::Analysis)], album: bool, artist: bool) -> usize {
    let mut items: Vec<Item> = entries
        .iter()
        .map(|(t, a)| Item { album_key: album_key(t), artist_key: artist_key(t), top: a.top.clone(), v: a.verdict.clone().unwrap_or_default() })
        .collect();
    let has: Vec<bool> = entries.iter().map(|(_, a)| a.verdict.is_some()).collect();
    let mut changed = 0;
    if album {
        let mut g: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, it) in items.iter().enumerate() {
            if has[i] {
                if let Some(k) = &it.album_key {
                    g.entry(k.clone()).or_default().push(i);
                }
            }
        }
        for idxs in g.values() {
            changed += group_pass(&mut items, idxs, 4, 3, false, "συνέπεια άλμπουμ");
        }
    }
    if artist {
        let mut g: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, it) in items.iter().enumerate() {
            if has[i] && !it.artist_key.is_empty() {
                g.entry(it.artist_key.clone()).or_default().push(i);
            }
        }
        for idxs in g.values() {
            changed += group_pass(&mut items, idxs, 6, 4, true, "συνέπεια καλλιτέχνη");
        }
    }
    for ((_, a), it) in entries.iter_mut().zip(items) {
        if a.verdict.is_some() {
            a.verdict = Some(it.v);
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn labels() -> Vec<String> {
        ["Electronic---House", "Electronic---Techno", "Electronic---Euro House", "Electronic---Eurodance", "Rock---Pop Rock", "Rock---Punk", "Pop---Ballad", "Funk / Soul---Ballad", "Electronic---Experimental", "Rock---Experimental", "Hip Hop---Trap"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }
    fn t(l: &str, s: f32) -> Top {
        Top { label: l.into(), score: s }
    }
    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn mapping_uses_parent_hints() {
        let idx = LabelIndex::new(&labels());
        let (e, p) = idx.map(&names(&["House", "Ballad"]), &names(&["Pop"]));
        assert!(e.iter().any(|x| x.label == "Electronic---House" && x.unique));
        assert!(e.iter().any(|x| x.label == "Pop---Ballad"));
        assert!(!e.iter().any(|x| x.label == "Funk / Soul---Ballad"));
        assert!(p.contains(&"Electronic".to_string()));
        // ambiguous without a hint -> all candidates, not unique
        let (e, _) = idx.map(&names(&["Experimental"]), &[]);
        assert_eq!(e.len(), 2);
        assert!(e.iter().all(|x| !x.unique));
        // a parent genre in the same list narrows it
        let (e, _) = idx.map(&names(&["Experimental", "Electronic"]), &[]);
        assert_eq!(e.len(), 1);
        assert_eq!(norm("Drum & Bass"), norm("Drum n Bass"));
    }

    #[test]
    fn discogs_results_are_filtered() {
        let j = json!({"results":[
            {"title":"Daft Punk - Discovery","genre":["Electronic"],"style":["House","Disco"]},
            {"title":"Daft Punk - Discovery (Remastered)","genre":["Electronic"],"style":["House"]},
            {"title":"Someone Else - Discovery","genre":["Rock"],"style":["Punk"]},
            {"title":"Daft Punk - Homework","genre":["Electronic"],"style":["Techno"]}]});
        let (s, g) = discogs_parse(&j, "Daft Punk", Some("Discovery"));
        assert_eq!(s[0], "House");
        assert!(s.contains(&"Disco".to_string()));
        assert!(!s.contains(&"Punk".to_string()) && !s.contains(&"Techno".to_string()));
        assert_eq!(g, vec!["Electronic"]);
        // compilation: artist is not checked, only styles shared by at least half of the results count
        let (s, _) = discogs_parse(&j, "Various", None);
        assert_eq!(s, vec!["House"]);
    }

    #[test]
    fn musicbrainz_names() {
        let r = json!({"genres":[{"name":"house","count":3},{"name":"disco","count":1}],"tags":[{"name":"french","count":5},{"name":"bad","count":0}]});
        assert_eq!(mb_names(&r), vec!["french", "house", "disco"]);
        let j = json!({"recordings":[{"score":100,"title":"One More Time","artist-credit":[{"name":"Daft Punk"}],"tags":[{"name":"house","count":2}]}]});
        assert!(mb_search_pick(&j, "Daft Punk", "One More Time").is_some());
        assert!(mb_search_pick(&j, "Metallica", "One More Time").is_none());
    }

    fn ev(d: &[&str], dp: &[&str]) -> Evidence {
        Evidence { discogs: d.iter().map(|l| Ev { label: l.to_string(), unique: true }).collect(), discogs_parents: names(dp), ..Default::default() }
    }

    #[test]
    fn decisions() {
        // 1. agreement
        let top = vec![t("Electronic---Techno", 0.4), t("Electronic---House", 0.3)];
        let v = decide(&top, &ev(&["Electronic---House"], &["Electronic"]), 0.6, 0.2);
        assert_eq!(v.status, Status::Agreed);
        assert_eq!(v.labels[0].label, "Electronic---House"); // the confirmed one wins over MAEST's first
        assert!(v.conf > 0.75);
        // 2a. MAEST unsure, database decides
        let top = vec![t("Rock---Punk", 0.3), t("Rock---Pop Rock", 0.2)];
        let v = decide(&top, &ev(&["Electronic---House"], &["Electronic"]), 0.6, 0.2);
        assert_eq!(v.status, Status::Database);
        assert_eq!(v.labels[0].label, "Electronic---House");
        // 2b. MAEST very sure but contradicts the databases -> review
        let top = vec![t("Rock---Punk", 0.8)];
        assert_eq!(decide(&top, &ev(&["Electronic---House"], &["Electronic"]), 0.6, 0.2).status, Status::Review);
        // 2c. MAEST very sure and the parent genre agrees
        let top = vec![t("Electronic---Techno", 0.8)];
        assert_eq!(decide(&top, &ev(&["Electronic---House"], &["Electronic"]), 0.6, 0.2).status, Status::Agreed);
        // 3. only the parent genre is known
        let top = vec![t("Rock---Punk", 0.4), t("Electronic---Techno", 0.2)];
        let v = decide(&top, &ev(&[], &["Electronic"]), 0.6, 0.2);
        assert_eq!(v.status, Status::Agreed);
        assert_eq!(v.labels[0].label, "Electronic---Techno");
        // 4. nobody knows the track
        assert_eq!(decide(&[t("Rock---Punk", 0.4)], &Evidence::default(), 0.6, 0.2).status, Status::Maest);
        assert_eq!(decide(&[t("Rock---Punk", 0.1)], &Evidence::default(), 0.6, 0.2).status, Status::Review);
        assert_eq!(decide(&[], &Evidence::default(), 0.6, 0.2).status, Status::Review);
        // ambiguous database styles are not used as the answer
        let mut e = ev(&[], &[]);
        e.discogs = vec![Ev { label: "Electronic---Experimental".into(), unique: false }, Ev { label: "Rock---Experimental".into(), unique: false }];
        let v = decide(&[t("Pop---Ballad", 0.3)], &e, 0.6, 0.2);
        assert_ne!(v.status, Status::Database);
    }

    #[test]
    fn allowed_labels() {
        let mk = |g: &[&str]| Track { genres: g.iter().map(|s| s.to_string()).collect(), ..Default::default() };
        let tracks: Vec<Track> = (0..6).map(|_| mk(&["House"])).chain((0..6).map(|_| mk(&["Rock - Pop Rock"]))).chain([mk(&["Trap"])]).collect();
        let al = allowed_from_library(&tracks, 5);
        assert!(label_allowed("Electronic---House", &al));
        assert!(label_allowed("Rock---Pop Rock", &al));
        assert!(label_allowed("Rock---Punk", &al)); // the parent "Rock" is used
        assert!(!label_allowed("Hip Hop---Trap", &al)); // only 1 file
        assert!(!label_allowed("Electronic---Techno", &al));
    }

    #[test]
    fn verdict_controls_what_is_written() {
        use crate::analysis::{Analysis, AnalysisOptions};
        let o = AnalysisOptions { top_n: 2, threshold: 15.0, ..Default::default() };
        let mut a = Analysis { top: vec![t("Rock---Punk", 0.7)], ..Default::default() };
        assert_eq!(a.genres(&o), vec!["Punk"]);
        a.verdict = Some(Verdict { status: Status::Database, labels: vec![t("Electronic---House", 0.8), t("Electronic---Techno", 0.05)], ..Default::default() });
        assert_eq!(a.genres(&o), vec!["House"]);
        a.verdict.as_mut().unwrap().status = Status::Review;
        assert!(a.genres(&o).is_empty());
    }

    #[test]
    fn checker_without_network_uses_restriction_and_thresholds() {
        let labs = labels();
        let off = VerifyOptions { discogs: false, musicbrainz: false, ..Default::default() };
        let tr = Track { artist: "A".into(), title: "T".into(), ..Default::default() };
        let a = crate::analysis::Analysis { top: vec![t("Electronic---Techno", 0.5), t("Rock---Punk", 0.2)], ..Default::default() };
        let c = Checker::new(&labs, "", "", off.clone(), None);
        assert_eq!(c.verify(&tr, &a).status, Status::Maest);
        // Techno is not in the library -> Punk is the only allowed guess
        let allowed: HashSet<String> = ["punk".to_string()].into();
        let c = Checker::new(&labs, "", "", off.clone(), Some(allowed));
        let v = c.verify(&tr, &a);
        assert_eq!(v.labels[0].label, "Rock---Punk");
        // nothing allowed -> review
        let c = Checker::new(&labs, "", "", off, Some(["jazz".to_string()].into()));
        assert_eq!(c.verify(&tr, &a).status, Status::Review);
    }

    fn entry(album: &str, label: &str, status: Status, alt: &[(&str, f32)]) -> (Track, crate::analysis::Analysis) {
        let tr = Track { artist: "Band".into(), album: album.into(), ..Default::default() };
        let mut top = vec![t(label, 0.4)];
        top.extend(alt.iter().map(|(l, s)| t(l, *s)));
        let a = crate::analysis::Analysis { top: top.clone(), verdict: Some(Verdict { status, labels: vec![t(label, 0.4)], conf: 0.4, ..Default::default() }), ..Default::default() };
        (tr, a)
    }

    #[test]
    fn album_consistency_fixes_outliers() {
        let mut v: Vec<(Track, crate::analysis::Analysis)> = vec![
            entry("LP", "Electronic---House", Status::Agreed, &[]),
            entry("LP", "Electronic---House", Status::Agreed, &[]),
            entry("LP", "Electronic---Techno", Status::Database, &[]),
            entry("LP", "Rock---Punk", Status::Maest, &[("Electronic---Techno", 0.1)]),
            entry("LP", "Rock---Punk", Status::Review, &[("Electronic---House", 0.2)]),
            entry("Other", "Rock---Punk", Status::Maest, &[]),
        ];
        let mut e: Vec<(&Track, &mut crate::analysis::Analysis)> = v.iter_mut().map(|(t, a)| (&*t, a)).collect();
        let n = consistency(&mut e, true, false);
        assert_eq!(n, 2);
        let s = |i: usize| v[i].1.verdict.as_ref().unwrap();
        assert_eq!(s(3).status, Status::Album);
        assert_eq!(s(3).labels[0].label, "Electronic---Techno");
        assert_eq!(s(4).labels[0].label, "Electronic---House"); // review resolved to the album's main style
        assert_eq!(s(5).status, Status::Maest); // other album untouched
        assert_eq!(s(0).status, Status::Agreed);
    }

    #[test]
    fn artist_consistency_only_resolves_review() {
        let mut v: Vec<(Track, crate::analysis::Analysis)> = (0..5).map(|i| entry(&format!("A{i}"), "Rock---Punk", Status::Agreed, &[])).collect();
        v.push(entry("B", "Electronic---Techno", Status::Maest, &[("Rock---Punk", 0.2)]));
        v.push(entry("C", "Electronic---Techno", Status::Review, &[("Rock---Punk", 0.2)]));
        let mut e: Vec<(&Track, &mut crate::analysis::Analysis)> = v.iter_mut().map(|(t, a)| (&*t, a)).collect();
        assert_eq!(consistency(&mut e, false, true), 1);
        assert_eq!(v[5].1.verdict.as_ref().unwrap().status, Status::Maest);
        assert_eq!(v[6].1.verdict.as_ref().unwrap().labels[0].label, "Rock---Punk");
    }
}
