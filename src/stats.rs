//! Library statistics: genres, artists, years, BPM, keys, quality, completeness and "where additions are needed".
use crate::edit::{format_key, parse_key, KeyFmt};
use crate::model::Track;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug, Default)]
pub struct GenreRow {
    pub name: String,
    pub files: usize,
    pub secs: f64,
    pub bytes: u64,
    pub artists: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ArtistRow {
    pub name: String,
    pub tracks: usize,
    pub secs: f64,
    pub bytes: u64,
    pub albums: usize,
    pub top_genre: String,
    pub no_bpm: usize,
    pub no_key: usize,
    pub no_genre: usize,
    pub no_cover: usize,
}

#[derive(Clone, Debug, Default)]
pub struct FolderRow {
    pub path: String,
    pub files: usize,
    pub no_genre: usize,
    pub no_bpm: usize,
    pub no_key: usize,
    pub no_cover: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Coverage {
    pub name: &'static str,
    pub have: usize,
    pub total: usize,
    /// where it is fixed in the program
    pub tool: &'static str,
}

#[derive(Default, Debug)]
pub struct Stats {
    pub files: usize,
    pub unreadable: usize,
    pub bytes: u64,
    pub secs: f64,
    pub formats: Vec<(String, usize)>,
    pub artists: Vec<ArtistRow>,
    pub no_artist: usize,
    pub albums: usize,
    pub genres_main: Vec<GenreRow>,
    pub genres_full: Vec<GenreRow>,
    pub no_genre: usize,
    pub decades: Vec<(String, usize)>,
    pub bpm: Vec<(String, usize)>,
    pub keys: Vec<(String, usize)>,
    pub keys_camelot: usize,
    pub keys_other_format: usize,
    pub keys_unparsable: usize,
    pub bitrate: Vec<(String, usize)>,
    pub sample_rate: Vec<(String, usize)>,
    pub channels: Vec<(String, usize)>,
    pub durations: Vec<(String, usize)>,
    pub coverage: Vec<Coverage>,
    pub folders: Vec<FolderRow>,
    pub advice: Vec<String>,
}

/// "Electronic - Deep House", "Electronic---Deep House" -> "Electronic"; anything else is kept as is.
pub fn main_genre(g: &str) -> String {
    let g = g.trim();
    let cut = [g.find("---"), g.find(" - ")].into_iter().flatten().min();
    match cut {
        Some(i) if i > 0 => g[..i].trim().to_string(),
        _ => g.to_string(),
    }
}

fn full_genre(g: &str) -> String {
    g.trim().replace("---", " - ")
}

fn bucket<const N: usize>(v: f64, edges: [f64; N], labels: &[&str]) -> String {
    let mut i = 0;
    while i < N && v >= edges[i] {
        i += 1;
    }
    labels[i].to_string()
}

fn counts(order: &[&str], m: HashMap<String, usize>) -> Vec<(String, usize)> {
    order.iter().map(|l| (l.to_string(), *m.get(*l).unwrap_or(&0))).collect()
}

pub fn pct(n: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        n as f64 * 100.0 / total as f64
    }
}

pub fn compute(tracks: &[Track]) -> Stats {
    let mut s = Stats::default();
    s.files = tracks.len();
    let readable: Vec<&Track> = tracks.iter().filter(|t| t.readable()).collect();
    s.unreadable = tracks.len() - readable.len();
    let n = readable.len();

    let mut fmt: HashMap<String, usize> = HashMap::new();
    let mut art: HashMap<String, (ArtistRow, HashSet<String>, HashMap<String, usize>)> = HashMap::new();
    let mut albums: HashSet<(String, String)> = HashSet::new();
    let mut gm: HashMap<String, (GenreRow, HashSet<String>)> = HashMap::new();
    let mut gf: HashMap<String, (GenreRow, HashSet<String>)> = HashMap::new();
    let (mut dec, mut bpm, mut key, mut br, mut sr, mut ch, mut du) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
    let mut folders: BTreeMap<String, FolderRow> = BTreeMap::new();
    let (mut with_year, mut with_album, mut with_title, mut with_artist, mut with_cover, mut with_genre, mut with_bpm, mut with_key) = (0, 0, 0, 0, 0, 0, 0, 0);

    for t in &readable {
        s.bytes += t.size;
        s.secs += t.duration;
        *fmt.entry(t.ext.to_uppercase()).or_default() += 1;
        let artist = t.artist.trim().to_string();
        let akey = artist.to_lowercase();
        let has_genre = t.genres.iter().any(|g| !g.trim().is_empty());
        let has_key = !t.key.trim().is_empty();
        let has_bpm = t.bpm.is_some();
        if artist.is_empty() {
            s.no_artist += 1;
        } else {
            with_artist += 1;
            let e = art.entry(akey.clone()).or_insert_with(|| (ArtistRow { name: artist.clone(), ..Default::default() }, HashSet::new(), HashMap::new()));
            e.0.tracks += 1;
            e.0.secs += t.duration;
            e.0.bytes += t.size;
            if !has_bpm {
                e.0.no_bpm += 1;
            }
            if !has_key {
                e.0.no_key += 1;
            }
            if !has_genre {
                e.0.no_genre += 1;
            }
            if !t.has_cover {
                e.0.no_cover += 1;
            }
            if !t.album.trim().is_empty() {
                e.1.insert(t.album.trim().to_lowercase());
            }
            for g in &t.genres {
                if !g.trim().is_empty() {
                    *e.2.entry(main_genre(g)).or_default() += 1;
                }
            }
        }
        if !t.album.trim().is_empty() {
            with_album += 1;
            albums.insert((akey.clone(), t.album.trim().to_lowercase()));
        }
        if !t.title.trim().is_empty() {
            with_title += 1;
        }
        if t.has_cover {
            with_cover += 1;
        }
        // genres (a file with two genres counts in both: percentages are "share of files")
        if has_genre {
            with_genre += 1;
            let mut seen_m = HashSet::new();
            let mut seen_f = HashSet::new();
            for g in t.genres.iter().filter(|g| !g.trim().is_empty()) {
                let (m, f) = (main_genre(g), full_genre(g));
                if seen_m.insert(m.to_lowercase()) {
                    let e = gm.entry(m.to_lowercase()).or_insert_with(|| (GenreRow { name: m.clone(), ..Default::default() }, HashSet::new()));
                    e.0.files += 1;
                    e.0.secs += t.duration;
                    e.0.bytes += t.size;
                    if !akey.is_empty() {
                        e.1.insert(akey.clone());
                    }
                }
                if seen_f.insert(f.to_lowercase()) {
                    let e = gf.entry(f.to_lowercase()).or_insert_with(|| (GenreRow { name: f.clone(), ..Default::default() }, HashSet::new()));
                    e.0.files += 1;
                    e.0.secs += t.duration;
                    e.0.bytes += t.size;
                    if !akey.is_empty() {
                        e.1.insert(akey.clone());
                    }
                }
            }
        } else {
            s.no_genre += 1;
        }
        // years
        match t.year {
            Some(y) if (1900..=2100).contains(&y) => {
                with_year += 1;
                *dec.entry(format!("{}s", y / 10 * 10)).or_insert(0usize) += 1;
            }
            Some(_) => *dec.entry("μη έγκυρο έτος".to_string()).or_insert(0usize) += 1,
            None => *dec.entry("χωρίς έτος".to_string()).or_insert(0usize) += 1,
        }
        // bpm
        match t.bpm {
            Some(b) => {
                with_bpm += 1;
                *bpm.entry(bucket(b as f64, [70.0, 90.0, 110.0, 130.0, 150.0, 170.0], &["< 70", "70–89", "90–109", "110–129", "130–149", "150–169", "≥ 170"])).or_insert(0usize) += 1;
            }
            None => *bpm.entry("χωρίς BPM".to_string()).or_insert(0usize) += 1,
        }
        // key
        if has_key {
            with_key += 1;
            match parse_key(&t.key) {
                Some(k) => {
                    let cam = format_key(k, KeyFmt::Camelot);
                    if t.key.trim().eq_ignore_ascii_case(&cam) {
                        s.keys_camelot += 1;
                    } else {
                        s.keys_other_format += 1;
                    }
                    *key.entry(cam).or_insert(0usize) += 1;
                }
                None => {
                    s.keys_unparsable += 1;
                    *key.entry("μη αναγνωρίσιμο".to_string()).or_insert(0usize) += 1;
                }
            }
        } else {
            *key.entry("χωρίς Key".to_string()).or_insert(0usize) += 1;
        }
        // quality
        *br.entry(if t.bitrate == 0 { "άγνωστο".to_string() } else { bucket(t.bitrate as f64, [128.0, 192.0, 256.0, 320.0], &["< 128 kbps", "128–191", "192–255", "256–319", "≥ 320"]) }).or_insert(0usize) += 1;
        *sr.entry(if t.sample_rate == 0 { "άγνωστο".to_string() } else { format!("{:.1} kHz", t.sample_rate as f64 / 1000.0) }).or_insert(0usize) += 1;
        *ch.entry(match t.channels { 0 => "άγνωστο", 1 => "Mono", 2 => "Stereo", _ => "Πολυκάναλο" }.to_string()).or_insert(0usize) += 1;
        *du.entry(bucket(t.duration, [60.0, 180.0, 300.0, 480.0, 900.0], &["< 1 λεπτό", "1–3 λεπτά", "3–5", "5–8", "8–15", "> 15 λεπτά"])).or_insert(0usize) += 1;
        // folder
        let f = folders.entry(t.dir().display().to_string()).or_insert_with(|| FolderRow { path: t.dir().display().to_string(), ..Default::default() });
        f.files += 1;
        if !has_genre {
            f.no_genre += 1;
        }
        if !has_bpm {
            f.no_bpm += 1;
        }
        if !has_key {
            f.no_key += 1;
        }
        if !t.has_cover {
            f.no_cover += 1;
        }
    }

    s.albums = albums.len();
    s.formats = { let mut v: Vec<_> = fmt.into_iter().collect(); v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0))); v };
    s.artists = art
        .into_values()
        .map(|(mut r, al, g)| {
            r.albums = al.len();
            r.top_genre = g.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|x| x.0).unwrap_or_default();
            r
        })
        .collect();
    s.artists.sort_by(|a, b| b.tracks.cmp(&a.tracks).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    let fin = |m: HashMap<String, (GenreRow, HashSet<String>)>| {
        let mut v: Vec<GenreRow> = m.into_values().map(|(mut r, a)| { r.artists = a.len(); r }).collect();
        v.sort_by(|a, b| b.files.cmp(&a.files).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        v
    };
    s.genres_main = fin(gm);
    s.genres_full = fin(gf);
    let mut dv: Vec<(String, usize)> = dec.into_iter().collect();
    dv.sort_by(|a, b| {
        let rank = |l: &str| if l.starts_with("χωρίς") { 2 } else if l.starts_with("μη") { 1 } else { 0 };
        rank(&a.0).cmp(&rank(&b.0)).then(a.0.cmp(&b.0))
    });
    s.decades = dv;
    s.bpm = counts(&["< 70", "70–89", "90–109", "110–129", "130–149", "150–169", "≥ 170", "χωρίς BPM"], bpm);
    let mut kv: Vec<(String, usize)> = vec![];
    for letter in ["A", "B"] {
        for i in 1..=12 {
            let l = format!("{i}{letter}");
            kv.push((l.clone(), *key.get(&l).unwrap_or(&0)));
        }
    }
    for extra in ["μη αναγνωρίσιμο", "χωρίς Key"] {
        kv.push((extra.to_string(), *key.get(extra).unwrap_or(&0)));
    }
    s.keys = kv;
    s.bitrate = counts(&["< 128 kbps", "128–191", "192–255", "256–319", "≥ 320", "άγνωστο"], br);
    let mut srv: Vec<_> = sr.into_iter().collect();
    srv.sort_by(|a, b| b.1.cmp(&a.1));
    s.sample_rate = srv;
    s.channels = counts(&["Stereo", "Mono", "Πολυκάναλο", "άγνωστο"], ch);
    s.durations = counts(&["< 1 λεπτό", "1–3 λεπτά", "3–5", "5–8", "8–15", "> 15 λεπτά"], du);
    s.coverage = vec![
        Coverage { name: "Καλλιτέχνης", have: with_artist, total: n, tool: "Επεξεργασία tags → από όνομα αρχείου" },
        Coverage { name: "Τίτλος", have: with_title, total: n, tool: "Επεξεργασία tags → από όνομα αρχείου" },
        Coverage { name: "Άλμπουμ", have: with_album, total: n, tool: "Επεξεργασία tags / Εξώφυλλα" },
        Coverage { name: "Έτος", have: with_year, total: n, tool: "Επεξεργασία tags" },
        Coverage { name: "Είδος (genre)", have: with_genre, total: n, tool: "Ανάλυση ήχου (MAEST)" },
        Coverage { name: "BPM", have: with_bpm, total: n, tool: "Ανάλυση ήχου (Tempo)" },
        Coverage { name: "Key", have: with_key, total: n, tool: "Ανάλυση ήχου (Key)" },
        Coverage { name: "Εξώφυλλο", have: with_cover, total: n, tool: "Εξώφυλλα" },
    ];
    let mut fv: Vec<FolderRow> = folders.into_values().collect();
    fv.sort_by(|a, b| b.files.cmp(&a.files).then(a.path.cmp(&b.path)));
    s.folders = fv;
    s.advice = advice(&s);
    s
}

fn advice(s: &Stats) -> Vec<String> {
    let mut a = vec![];
    let n = s.files - s.unreadable;
    if s.unreadable > 0 {
        a.push(format!("{} αρχεία δεν διαβάζονται: τρέξε «Επισκευή MP3» πρώτα.", s.unreadable));
    }
    let mut cov: Vec<&Coverage> = s.coverage.iter().filter(|c| c.have < c.total).collect();
    cov.sort_by(|x, y| (y.total - y.have).cmp(&(x.total - x.have)));
    for c in cov {
        a.push(format!("{}: λείπει από {} αρχεία ({:.1}%) → {}.", c.name, c.total - c.have, pct(c.total - c.have, c.total), c.tool));
    }
    if s.keys_other_format > 0 {
        a.push(format!("{} κλειδιά δεν είναι σε Camelot → Επεξεργασία tags → «Μορφή Key».", s.keys_other_format));
    }
    if s.keys_unparsable > 0 {
        a.push(format!("{} κλειδιά δεν αναγνωρίζονται ως τονικότητα → έλεγξέ τα στην Προβολή tags.", s.keys_unparsable));
    }
    if let Some(top) = s.genres_main.first() {
        let share = pct(top.files, n);
        if share >= 40.0 {
            a.push(format!("Το «{}» είναι το {:.0}% της βιβλιοθήκης — αν θες ισορροπία, χρειάζονται περισσότερα από τα άλλα είδη.", top.name, share));
        }
    }
    let thin: Vec<&GenreRow> = s.genres_main.iter().filter(|g| g.files < 20).collect();
    if !thin.is_empty() {
        let names: Vec<String> = thin.iter().take(8).map(|g| format!("{} ({})", g.name, g.files)).collect();
        a.push(format!("{} είδη έχουν λιγότερα από 20 κομμάτια: {}{}.", thin.len(), names.join(", "), if thin.len() > 8 { "…" } else { "" }));
    }
    let single = s.artists.iter().filter(|r| r.tracks == 1).count();
    if !s.artists.is_empty() && pct(single, s.artists.len()) >= 50.0 {
        a.push(format!("{} από τους {} καλλιτέχνες ({:.0}%) έχουν μόνο 1 κομμάτι.", single, s.artists.len(), pct(single, s.artists.len())));
    }
    let low: usize = s.bitrate.iter().filter(|(l, _)| l.starts_with("< 128") || l.starts_with("128")).map(|x| x.1).sum();
    if low > 0 {
        a.push(format!("{} αρχεία έχουν bitrate κάτω από 192 kbps → Έλεγχος ήχου (αν είναι ψεύτικα, αντικατάστησέ τα).", low));
    }
    let mut worst: Vec<&FolderRow> = s.folders.iter().filter(|f| f.files >= 5).collect();
    worst.sort_by(|x, y| {
        let m = |f: &FolderRow| f.no_genre + f.no_bpm + f.no_key + f.no_cover;
        (m(y) as f64 / y.files as f64).partial_cmp(&(m(x) as f64 / x.files as f64)).unwrap()
    });
    if let Some(f) = worst.first() {
        let m = f.no_genre + f.no_bpm + f.no_key + f.no_cover;
        if m > 0 {
            a.push(format!("Φάκελος με τις περισσότερες ελλείψεις: {} ({} αρχεία, {:.0}% πεδίων λείπουν).", f.path, f.files, pct(m, f.files * 4)));
        }
    }
    if a.is_empty() {
        a.push("Δεν βρέθηκαν σημαντικές ελλείψεις.".into());
    }
    a
}

pub fn hours(secs: f64) -> String {
    let h = secs / 3600.0;
    if h >= 100.0 {
        format!("{:.0} ώρες", h)
    } else {
        format!("{:.1} ώρες", h)
    }
}

fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

impl Stats {
    pub fn summary_text(&self) -> String {
        let n = self.files - self.unreadable;
        let mut t = format!(
            "Βιβλιοθήκη: {} αρχεία · {} · {} · {} καλλιτέχνες · {} άλμπουμ · {} κύρια είδη\n\nΤι χρειάζεται προσθήκη:\n",
            self.files,
            crate::util::human_size(self.bytes),
            hours(self.secs),
            self.artists.len(),
            self.albums,
            self.genres_main.len()
        );
        for l in &self.advice {
            t.push_str(&format!("• {l}\n"));
        }
        t.push_str("\nΚάλυψη πεδίων:\n");
        for c in &self.coverage {
            t.push_str(&format!("  {:<14} {:>6} / {} ({:.1}%)\n", c.name, c.have, n, pct(c.have, c.total)));
        }
        t
    }

    /// One CSV with several sections (UTF-8 with BOM, for Excel).
    pub fn to_csv(&self) -> String {
        let n = self.files - self.unreadable;
        let mut o = String::from("\u{feff}");
        let sec = |o: &mut String, title: &str, head: &str| {
            o.push_str(&format!("\n# {title}\n{head}\n"));
        };
        sec(&mut o, "Σύνολα", "μέγεθος,τιμή");
        for (k, v) in [
            ("αρχεία", self.files.to_string()),
            ("δεν διαβάζονται", self.unreadable.to_string()),
            ("συνολικό μέγεθος (bytes)", self.bytes.to_string()),
            ("συνολική διάρκεια (ώρες)", format!("{:.2}", self.secs / 3600.0)),
            ("καλλιτέχνες", self.artists.len().to_string()),
            ("άλμπουμ", self.albums.to_string()),
        ] {
            o.push_str(&format!("{},{}\n", q(k), v));
        }
        sec(&mut o, "Κάλυψη πεδίων", "πεδίο,έχουν,σύνολο,ποσοστό %,πού διορθώνεται");
        for c in &self.coverage {
            o.push_str(&format!("{},{},{},{:.1},{}\n", q(c.name), c.have, n, pct(c.have, c.total), q(c.tool)));
        }
        sec(&mut o, "Κύρια είδη", "είδος,αρχεία,ποσοστό %,ώρες,καλλιτέχνες");
        for g in &self.genres_main {
            o.push_str(&format!("{},{},{:.2},{:.2},{}\n", q(&g.name), g.files, pct(g.files, n), g.secs / 3600.0, g.artists));
        }
        o.push_str(&format!("{},{},{:.2},,\n", q("(χωρίς είδος)"), self.no_genre, pct(self.no_genre, n)));
        sec(&mut o, "Είδη (πλήρη)", "είδος,αρχεία,ποσοστό %,ώρες,καλλιτέχνες");
        for g in &self.genres_full {
            o.push_str(&format!("{},{},{:.2},{:.2},{}\n", q(&g.name), g.files, pct(g.files, n), g.secs / 3600.0, g.artists));
        }
        sec(&mut o, "Καλλιτέχνες", "καλλιτέχνης,κομμάτια,ποσοστό %,ώρες,άλμπουμ,κύριο είδος,χωρίς BPM,χωρίς Key,χωρίς genre,χωρίς εξώφυλλο");
        for a in &self.artists {
            o.push_str(&format!("{},{},{:.3},{:.2},{},{},{},{},{},{}\n", q(&a.name), a.tracks, pct(a.tracks, n), a.secs / 3600.0, a.albums, q(&a.top_genre), a.no_bpm, a.no_key, a.no_genre, a.no_cover));
        }
        for (title, rows) in [("Δεκαετίες", &self.decades), ("BPM", &self.bpm), ("Key (Camelot)", &self.keys), ("Bitrate", &self.bitrate), ("Sample rate", &self.sample_rate), ("Κανάλια", &self.channels), ("Διάρκεια", &self.durations), ("Μορφές αρχείων", &self.formats)] {
            sec(&mut o, title, "κατηγορία,αρχεία,ποσοστό %");
            for (l, c) in rows.iter() {
                o.push_str(&format!("{},{},{:.2}\n", q(l), c, pct(*c, n)));
            }
        }
        sec(&mut o, "Φάκελοι", "φάκελος,αρχεία,χωρίς genre,χωρίς BPM,χωρίς Key,χωρίς εξώφυλλο");
        for f in &self.folders {
            o.push_str(&format!("{},{},{},{},{},{}\n", q(&f.path), f.files, f.no_genre, f.no_bpm, f.no_key, f.no_cover));
        }
        sec(&mut o, "Τι χρειάζεται προσθήκη", "παρατήρηση");
        for l in &self.advice {
            o.push_str(&format!("{}\n", q(l)));
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(artist: &str, genres: &[&str], bpm: Option<f32>, key: &str, year: Option<u32>, dir: &str) -> Track {
        Track {
            path: format!("{dir}/{artist}-{}.mp3", genres.len()).into(),
            size: 1_000_000,
            ext: "mp3".into(),
            artist: artist.into(),
            title: "T".into(),
            genres: genres.iter().map(|s| s.to_string()).collect(),
            bpm,
            key: key.into(),
            year,
            has_cover: true,
            duration: 200.0,
            bitrate: 320,
            sample_rate: 44100,
            channels: 2,
            ..Default::default()
        }
    }

    #[test]
    fn main_genre_split() {
        assert_eq!(main_genre("Electronic - Deep House"), "Electronic");
        assert_eq!(main_genre("Electronic---Deep House"), "Electronic");
        assert_eq!(main_genre("Hip Hop - RnB/Swing"), "Hip Hop");
        assert_eq!(main_genre("Ambient / Breakbeat"), "Ambient / Breakbeat");
        assert_eq!(main_genre("House"), "House");
    }

    #[test]
    fn counts_and_percentages() {
        let tr = vec![
            t("A", &["Electronic - House"], Some(124.0), "8A", Some(1999), "/m/a"),
            t("a ", &["Electronic - Ambient", "Jazz"], None, "Am", Some(2005), "/m/a"),
            t("B", &[], Some(90.0), "", None, "/m/b"),
            t("", &["Jazz"], Some(200.0), "zzz", Some(1850), "/m/b"),
        ];
        let s = compute(&tr);
        assert_eq!(s.files, 4);
        assert_eq!(s.artists.len(), 2); // "A" and "a " are the same artist
        assert_eq!(s.artists[0].tracks, 2);
        assert_eq!(s.no_artist, 1);
        assert_eq!(s.no_genre, 1);
        let el = s.genres_main.iter().find(|g| g.name == "Electronic").unwrap();
        assert_eq!(el.files, 2);
        assert_eq!(el.artists, 1);
        let jazz = s.genres_main.iter().find(|g| g.name == "Jazz").unwrap();
        assert_eq!(jazz.files, 2);
        assert_eq!(s.keys_camelot, 1);
        assert_eq!(s.keys_other_format, 1);
        assert_eq!(s.keys_unparsable, 1);
        assert_eq!(s.bpm.iter().find(|x| x.0 == "χωρίς BPM").unwrap().1, 1);
        assert_eq!(s.bpm.iter().find(|x| x.0 == "≥ 170").unwrap().1, 1);
        assert_eq!(s.decades.iter().find(|x| x.0 == "1990s").unwrap().1, 1);
        assert_eq!(s.decades.iter().find(|x| x.0 == "μη έγκυρο έτος").unwrap().1, 1);
        // every histogram adds up to the number of files
        for h in [&s.bpm, &s.keys, &s.bitrate, &s.durations, &s.channels, &s.decades, &s.formats] {
            assert_eq!(h.iter().map(|x| x.1).sum::<usize>(), 4);
        }
        assert_eq!(s.coverage.iter().find(|c| c.name == "BPM").unwrap().have, 3);
        assert!(s.advice.iter().any(|l| l.contains("Camelot")));
        let csv = s.to_csv();
        assert!(csv.starts_with('\u{feff}') && csv.contains("Κύρια είδη") && csv.contains("\"Electronic\",2,50.00"));
        assert!(s.summary_text().contains("Τι χρειάζεται προσθήκη"));
    }

    #[test]
    fn empty_library_does_not_panic() {
        let s = compute(&[]);
        assert_eq!(s.files, 0);
        let _ = s.to_csv();
        let _ = s.summary_text();
    }
}
