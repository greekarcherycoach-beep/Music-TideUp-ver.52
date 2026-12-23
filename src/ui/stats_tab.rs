//! "Στατιστικά": a complete picture of the library — genres, artists, years, BPM, keys, quality, completeness per
//! field and per folder, and where additions are needed. Follows the active focus (if any).
use super::widgets::{card_full as card, section};

fn wcard(ui: &mut egui::Ui, w: f32, f: impl FnOnce(&mut egui::Ui)) {
    card(ui, |ui| {
        ui.set_width((w - 44.0).max(300.0));
        f(ui)
    });
}
use super::TabCtx;
use crate::stats::{self, pct, Stats};
use crate::theme;
use crate::util;
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

/// One table cell: shown text + number for sorting (NaN = sort by text).
#[derive(Clone)]
struct Cell {
    text: String,
    num: f64,
}

fn txt(s: impl Into<String>) -> Cell {
    Cell { text: s.into(), num: f64::NAN }
}
fn num(n: f64, text: impl Into<String>) -> Cell {
    Cell { text: text.into(), num: n }
}

#[derive(Default)]
struct SortTable {
    sort: usize,
    asc: bool,
    filter: String,
    view: Vec<usize>,
    key: Option<(usize, bool, String, usize)>,
}

impl SortTable {
    fn new(sort: usize) -> Self {
        SortTable { sort, asc: false, ..Default::default() }
    }

    fn ui(&mut self, ui: &mut egui::Ui, id: &str, heads: &[&str], widths: &[f32], rows: &[Vec<Cell>], rev: usize, height: f32) {
        ui.horizontal(|ui| {
            ui.label("🔍");
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("φίλτρο…").desired_width(220.0));
            ui.label(RichText::new(format!("{} γραμμές", self.view.len())).color(theme::DIM));
        });
        let key = (self.sort, self.asc, self.filter.clone(), rev);
        if self.key.as_ref() != Some(&key) {
            let f = self.filter.to_lowercase();
            let mut v: Vec<usize> = (0..rows.len()).filter(|&i| f.is_empty() || rows[i].iter().any(|c| c.text.to_lowercase().contains(&f))).collect();
            let s = self.sort.min(heads.len().saturating_sub(1));
            v.sort_by(|&a, &b| {
                let (x, y) = (&rows[a][s], &rows[b][s]);
                let o = if x.num.is_nan() || y.num.is_nan() { x.text.to_lowercase().cmp(&y.text.to_lowercase()) } else { x.num.partial_cmp(&y.num).unwrap_or(std::cmp::Ordering::Equal) };
                if self.asc { o } else { o.reverse() }
            });
            self.view = v;
            self.key = Some(key);
        }
        let mut tb = TableBuilder::new(ui).id_salt(id).striped(true).resizable(true).max_scroll_height(height);
        for (i, w) in widths.iter().enumerate() {
            tb = if i + 1 == widths.len() { tb.column(Column::remainder().at_least(*w).clip(true)) } else { tb.column(Column::initial(*w).at_least(40.0).clip(true)) };
        }
        let (sort, asc) = (&mut self.sort, &mut self.asc);
        tb.header(26.0, |mut h| {
            for (i, t) in heads.iter().enumerate() {
                h.col(|ui| {
                    let arrow = if *sort == i { if *asc { " ▲" } else { " ▼" } } else { "" };
                    if ui.add(egui::Label::new(RichText::new(format!("{t}{arrow}")).strong().color(theme::TEXT)).sense(egui::Sense::click())).clicked() {
                        if *sort == i {
                            *asc = !*asc;
                        } else {
                            *sort = i;
                            *asc = !rows.first().map(|r| r[i].num.is_nan()).unwrap_or(true) && false || rows.first().map(|r| r[i].num.is_nan()).unwrap_or(false);
                        }
                    }
                });
            }
        })
        .body(|body| {
            let view = &self.view;
            body.rows(24.0, view.len(), |mut row| {
                let r = &rows[view[row.index()]];
                for c in r {
                    row.col(|ui| {
                        ui.label(c.text.as_str());
                    });
                }
            });
        });
    }
}

/// Horizontal bar with the value written next to it.
fn bar(ui: &mut egui::Ui, label: &str, label_w: f32, count: usize, max: usize, total: usize, color: Color32) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(label_w, 20.0), egui::Sense::hover());
        ui.painter().with_clip_rect(rect).text(rect.left_center(), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), theme::TEXT);
        let w = 260.0;
        let (r, _) = ui.allocate_exact_size(egui::vec2(w, 16.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 4.0, theme::PANEL_DARK);
        if max > 0 && count > 0 {
            let mut f = r;
            f.set_width((w * count as f32 / max as f32).max(2.0));
            ui.painter().rect_filled(f, 4.0, color);
        }
        ui.label(RichText::new(format!("{count} · {:.1}%", pct(count, total))).color(theme::MUTED));
    });
}

fn histogram(ui: &mut egui::Ui, title: &str, rows: &[(String, usize)], total: usize, color: Color32) {
    ui.label(RichText::new(title).strong().color(theme::TEXT));
    let max = rows.iter().map(|r| r.1).max().unwrap_or(0);
    for (l, c) in rows {
        let col = if l.starts_with("χωρίς") || l.starts_with("μη ") || l == "άγνωστο" { theme::WARN } else { color };
        bar(ui, l, 120.0, *c, max, total, col);
    }
}

#[derive(Default)]
pub struct StatsTab {
    stats: Option<Stats>,
    computed_for: usize,
    rev: usize,
    dirty: bool,
    artists: SortTable,
    genres: SortTable,
    folders: SortTable,
    show_all_main: bool,
    msg: String,
}

impl StatsTab {
    pub fn on_refresh(&mut self, _removed: &[std::path::PathBuf], _changed: &[std::path::PathBuf]) {
        self.dirty = true;
    }

    fn recompute(&mut self, cx: &TabCtx) {
        self.stats = Some(stats::compute(&cx.lib.tracks));
        self.computed_for = cx.lib.len();
        self.rev += 1;
        self.dirty = false;
        if self.artists.sort == 0 && !self.artists.asc && self.artists.key.is_none() {
            self.artists = SortTable::new(1);
            self.genres = SortTable::new(1);
            self.folders = SortTable::new(1);
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut TabCtx) {
        if self.dirty || self.stats.is_none() || self.computed_for != cx.lib.len() {
            self.recompute(cx);
        }
        let Some(s) = self.stats.as_ref() else { return };
        let n = s.files - s.unreadable;
        if s.files == 0 {
            ui.label(RichText::new("Δεν υπάρχουν αρχεία. Σάρωσε πρώτα έναν φάκελο.").color(theme::MUTED));
            return;
        }
        let mut export = false;
        let mut copy = false;
        let w = ui.available_width() - 14.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("📄 Εξαγωγή όλων σε CSV").on_hover_text("Ένα αρχείο CSV (UTF-8, ανοίγει σωστά στο Excel) με όλους τους πίνακες.").clicked() {
                    export = true;
                }
                if ui.button("📋 Αντιγραφή σύνοψης").clicked() {
                    copy = true;
                }
                if !self.msg.is_empty() {
                    ui.label(RichText::new(&self.msg).color(theme::OK));
                }
            });
            ui.add_space(6.0);

            // ---- totals
            wcard(ui, w, |ui| {
                section(ui, "Σ", "Σύνολα", theme::ACCENT);
                ui.add_space(4.0);
                let items: Vec<(String, &str)> = vec![
                    (s.files.to_string(), "αρχεία"),
                    (util::human_size(s.bytes), "συνολικό μέγεθος"),
                    (stats::hours(s.secs), "συνολική διάρκεια"),
                    (s.artists.len().to_string(), "καλλιτέχνες"),
                    (s.albums.to_string(), "άλμπουμ"),
                    (s.genres_main.len().to_string(), "κύρια είδη"),
                    (s.genres_full.len().to_string(), "είδη/στυλ"),
                    (format!("{:.1} λεπτά", if n > 0 { s.secs / 60.0 / n as f64 } else { 0.0 }), "μέση διάρκεια"),
                ];
                for chunk in items.chunks(4) {
                    ui.horizontal(|ui| {
                        for (v, l) in chunk {
                            ui.vertical(|ui| {
                                ui.set_min_width(200.0);
                                ui.label(RichText::new(v.as_str()).size(24.0).strong().color(theme::TEXT));
                                ui.label(RichText::new(*l).color(theme::MUTED));
                            });
                        }
                    });
                    ui.add_space(4.0);
                }
                if s.unreadable > 0 {
                    ui.label(RichText::new(format!("⚠ {} αρχεία δεν διαβάζονται και δεν περιλαμβάνονται στα ποσοστά.", s.unreadable)).color(theme::WARN));
                }
                let fm: Vec<String> = s.formats.iter().map(|(f, c)| format!("{f}: {c} ({:.1}%)", pct(*c, n))).collect();
                ui.label(RichText::new(format!("Μορφές: {}", fm.join(" · "))).color(theme::MUTED));
            });
            ui.add_space(10.0);

            // ---- advice
            wcard(ui, w, |ui| {
                section(ui, "➕", "Τι χρειάζεται προσθήκη", theme::ORANGE);
                ui.add_space(4.0);
                for l in &s.advice {
                    ui.label(RichText::new(format!("• {l}")).color(theme::TEXT_SOFT));
                }
            });
            ui.add_space(10.0);

            // ---- coverage
            wcard(ui, w, |ui| {
                section(ui, "✔", "Πόσο πλήρη είναι τα tags", theme::OK);
                ui.add_space(4.0);
                for c in &s.coverage {
                    let p = pct(c.have, c.total);
                    let col = if p >= 95.0 { theme::OK } else if p >= 60.0 { theme::WARN } else { theme::DANGER };
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(130.0, 20.0), egui::Sense::hover());
                        ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, c.name, egui::FontId::proportional(14.0), theme::TEXT);
                        let (r, _) = ui.allocate_exact_size(egui::vec2(260.0, 16.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 4.0, theme::PANEL_DARK);
                        let mut f = r;
                        f.set_width((260.0 * p as f32 / 100.0).max(if c.have > 0 { 2.0 } else { 0.0 }));
                        ui.painter().rect_filled(f, 4.0, col);
                        ui.label(RichText::new(format!("{} / {} · {:.1}%", c.have, c.total, p)).color(theme::MUTED));
                        if c.have < c.total {
                            ui.label(RichText::new(format!("λείπουν {} → {}", c.total - c.have, c.tool)).small().color(theme::DIM));
                        }
                    });
                }
            });
            ui.add_space(10.0);

            // ---- genres
            wcard(ui, w, |ui| {
                section(ui, "🏷", "Είδη", theme::PINK);
                ui.label(RichText::new("Ένα αρχείο με δύο είδη μετράει και στα δύο, γι' αυτό τα ποσοστά είναι «μερίδιο των αρχείων».").small().color(theme::DIM));
                ui.add_space(4.0);
                let max = s.genres_main.first().map(|g| g.files).unwrap_or(0).max(s.no_genre);
                let limit = if self.show_all_main { s.genres_main.len() } else { 25 };
                for g in s.genres_main.iter().take(limit) {
                    bar(ui, &format!("{}", g.name), 200.0, g.files, max, n, theme::PINK);
                }
                if s.no_genre > 0 {
                    bar(ui, "χωρίς είδος", 200.0, s.no_genre, max, n, theme::WARN);
                }
                if s.genres_main.len() > 25 {
                    let t = if self.show_all_main { "▲ λιγότερα" } else { &format!("▼ όλα τα {} κύρια είδη", s.genres_main.len()) };
                    if ui.small_button(t).clicked() {
                        self.show_all_main = !self.show_all_main;
                    }
                }
                ui.add_space(8.0);
                ui.label(RichText::new("Όλα τα είδη και στυλ (πατώντας στην επικεφαλίδα ταξινομείς):").strong().color(theme::TEXT));
                let rows: Vec<Vec<Cell>> = s
                    .genres_full
                    .iter()
                    .map(|g| vec![txt(g.name.clone()), num(g.files as f64, g.files.to_string()), num(pct(g.files, n), format!("{:.2}%", pct(g.files, n))), num(g.secs, stats::hours(g.secs)), num(g.artists as f64, g.artists.to_string())])
                    .collect();
                self.genres.ui(ui, "stats_genres", &["Είδος / στυλ", "Αρχεία", "Ποσοστό", "Διάρκεια", "Καλλιτέχνες"], &[300.0, 80.0, 80.0, 100.0, 90.0], &rows, self.rev, 320.0);
            });
            ui.add_space(10.0);

            // ---- artists
            wcard(ui, w, |ui| {
                section(ui, "👤", "Καλλιτέχνες", theme::CYAN);
                let single = s.artists.iter().filter(|a| a.tracks == 1).count();
                let top10: usize = s.artists.iter().take(10).map(|a| a.tracks).sum();
                ui.label(
                    RichText::new(format!(
                        "{} καλλιτέχνες · {} με 1 κομμάτι ({:.0}%) · οι 10 πρώτοι έχουν το {:.1}% των αρχείων · {} αρχεία χωρίς καλλιτέχνη",
                        s.artists.len(),
                        single,
                        pct(single, s.artists.len()),
                        pct(top10, n),
                        s.no_artist
                    ))
                    .color(theme::MUTED),
                );
                ui.add_space(4.0);
                let rows: Vec<Vec<Cell>> = s
                    .artists
                    .iter()
                    .map(|a| {
                        vec![
                            txt(a.name.clone()),
                            num(a.tracks as f64, a.tracks.to_string()),
                            num(pct(a.tracks, n), format!("{:.2}%", pct(a.tracks, n))),
                            num(a.secs, stats::hours(a.secs)),
                            num(a.albums as f64, a.albums.to_string()),
                            txt(a.top_genre.clone()),
                            num(a.no_bpm as f64, a.no_bpm.to_string()),
                            num(a.no_key as f64, a.no_key.to_string()),
                            num(a.no_genre as f64, a.no_genre.to_string()),
                            num(a.no_cover as f64, a.no_cover.to_string()),
                        ]
                    })
                    .collect();
                self.artists.ui(
                    ui,
                    "stats_artists",
                    &["Καλλιτέχνης", "Κομμάτια", "Ποσοστό", "Διάρκεια", "Άλμπουμ", "Κύριο είδος", "χωρίς BPM", "χωρίς Key", "χωρίς είδος", "χωρίς εξώφ."],
                    &[260.0, 70.0, 70.0, 90.0, 66.0, 170.0, 80.0, 80.0, 90.0, 80.0],
                    &rows,
                    self.rev,
                    380.0,
                );
            });
            ui.add_space(10.0);

            // ---- distributions
            wcard(ui, w, |ui| {
                section(ui, "📊", "Κατανομές", theme::BLUE);
                ui.add_space(4.0);
                ui.columns(2, |cols| {
                    histogram(&mut cols[0], "Δεκαετίες", &s.decades, n, theme::BLUE);
                    cols[0].add_space(10.0);
                    histogram(&mut cols[0], "BPM (τα μισά/διπλά BPM του DeepRhythm μπορεί να μπερδεύουν)", &s.bpm, n, theme::CYAN);
                    cols[0].add_space(10.0);
                    histogram(&mut cols[0], "Διάρκεια κομματιού", &s.durations, n, theme::GREEN);
                    cols[1].add_space(0.0);
                    histogram(&mut cols[1], "Τονικότητα (Camelot)", &s.keys, n, theme::ACCENT);
                    cols[1].add_space(10.0);
                    histogram(&mut cols[1], "Bitrate", &s.bitrate, n, theme::ORANGE);
                    cols[1].add_space(10.0);
                    histogram(&mut cols[1], "Sample rate", &s.sample_rate, n, theme::PINK);
                    cols[1].add_space(10.0);
                    histogram(&mut cols[1], "Κανάλια", &s.channels, n, theme::TEAL);
                });
            });
            ui.add_space(10.0);

            // ---- folders
            wcard(ui, w, |ui| {
                section(ui, "📁", "Φάκελοι: πού λείπουν στοιχεία", theme::WARN);
                ui.label(RichText::new("Ταξινόμησε ανά «χωρίς …» για να δεις ποιες παρτίδες χρειάζονται ανάλυση ή εξώφυλλα.").small().color(theme::DIM));
                let rows: Vec<Vec<Cell>> = s
                    .folders
                    .iter()
                    .map(|f| {
                        vec![
                            txt(f.path.clone()),
                            num(f.files as f64, f.files.to_string()),
                            num(f.no_genre as f64, format!("{} ({:.0}%)", f.no_genre, pct(f.no_genre, f.files))),
                            num(f.no_bpm as f64, format!("{} ({:.0}%)", f.no_bpm, pct(f.no_bpm, f.files))),
                            num(f.no_key as f64, format!("{} ({:.0}%)", f.no_key, pct(f.no_key, f.files))),
                            num(f.no_cover as f64, format!("{} ({:.0}%)", f.no_cover, pct(f.no_cover, f.files))),
                        ]
                    })
                    .collect();
                self.folders.ui(ui, "stats_folders", &["Φάκελος", "Αρχεία", "χωρίς είδος", "χωρίς BPM", "χωρίς Key", "χωρίς εξώφυλλο"], &[420.0, 70.0, 110.0, 110.0, 110.0, 120.0], &rows, self.rev, 320.0);
            });
            ui.add_space(20.0);
        });
        if copy {
            ui.ctx().copy_text(s.summary_text());
            self.msg = "Η σύνοψη αντιγράφηκε.".into();
        }
        if export {
            let name = format!("tideup-statistics-{}.csv", chrono::Local::now().format("%Y%m%d-%H%M%S"));
            if let Some(p) = rfd::FileDialog::new().set_file_name(&name).add_filter("CSV", &["csv"]).save_file() {
                self.msg = match std::fs::write(&p, s.to_csv()) {
                    Ok(_) => format!("Αποθηκεύτηκε: {}", p.display()),
                    Err(e) => format!("Σφάλμα αποθήκευσης: {e}"),
                };
            }
        }
    }
}
