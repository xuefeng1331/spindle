//! Search that ignores accents and case: "khong dang" finds "Không Đáng (不值得)".
use unicode_normalization::UnicodeNormalization;

/// Lowercase without accents: NFD, drop combining marks U+0300–U+036F, đ → d, then NFC so Hangul recomposes.
pub fn fold(s: &str) -> String {
    s.nfd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| if c == 'đ' || c == 'Đ' { 'd' } else { c })
        .flat_map(char::to_lowercase)
        .nfc()
        .collect()
}

/// Every row folded once up front, so a search only folds the query.
pub struct SearchIndex {
    keys: Vec<String>,
}

impl SearchIndex {
    /// Rows are (title, artist, folder).
    pub fn new<'a>(rows: impl Iterator<Item = (&'a str, Option<&'a str>, &'a str)>) -> Self {
        Self { keys: rows.map(|(t, a, f)| fold(&format!("{t} {} {f}", a.unwrap_or_default()))).collect() }
    }

    /// Indices of the rows containing every query term, in row order. An empty query matches every row.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let q = fold(query);
        let terms: Vec<&str> = q.split_whitespace().collect();
        (0..self.keys.len()).filter(|&i| terms.iter().all(|t| self.keys[i].contains(t))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: [(&str, Option<&str>, &str); 5] = [
        ("Không Đáng (不值得)", Some("梦飞船"), "China"),
        ("HARU HARU(하루하루)", Some("BIGBANG"), "kpop"),
        ("Nổi Gió Rồi (起风了)", Some("周深"), "China"),
        ("Haru", None, "Muzik"),
        ("Heat Waves", Some("Glass Animals"), "Muzik"),
    ];

    fn index() -> SearchIndex {
        SearchIndex::new(ROWS.iter().map(|&(t, a, f)| (t, a, f)))
    }

    #[test]
    fn fold_drops_accents_and_case() {
        assert_eq!(fold("Không Đáng"), "khong dang");
        assert_eq!(fold("Nổi gió rồi"), "noi gio roi");
        assert_eq!(fold("不值得"), "不值得");
        assert_eq!(fold("하루하루"), "하루하루");
    }

    #[test]
    fn search_ignores_accents() {
        assert_eq!(index().search("khong dang"), vec![0]);
        assert_eq!(index().search("KHÔNG"), vec![0]);
    }

    #[test]
    fn search_finds_chinese() {
        assert_eq!(index().search("值得"), vec![0]);
    }

    #[test]
    fn search_needs_every_term_across_title_artist_folder() {
        assert_eq!(index().search("haru"), vec![1, 3]);
        assert_eq!(index().search("kpop haru"), vec![1]);
        assert_eq!(index().search("glass heat"), vec![4]);
        assert_eq!(index().search("china haru"), Vec::<usize>::new());
    }

    #[test]
    fn empty_query_returns_everything() {
        assert_eq!(index().search(""), vec![0, 1, 2, 3, 4]);
        assert_eq!(index().search("   "), vec![0, 1, 2, 3, 4]);
    }

    /// The slowest of 20 searches over `n` songs.
    fn worst_search(n: usize) -> std::time::Duration {
        let rows: Vec<(String, String)> = (0..n).map(|i| (format!("Bài Hát Số {i} Không Đáng"), format!("Nghệ Sĩ {i}"))).collect();
        let idx = SearchIndex::new(rows.iter().map(|(t, a)| (t.as_str(), Some(a.as_str()), "Muzik")));
        let want = n - 1;
        (0..20)
            .map(|_| {
                let start = std::time::Instant::now();
                let hits = idx.search(&format!("khong dang {want}"));
                let took = start.elapsed();
                assert!(hits.contains(&want));
                took
            })
            .max()
            .unwrap()
    }

    #[test]
    #[ignore = "timing: run with cargo test --release -- --ignored --nocapture"]
    fn search_50k_under_16ms() {
        let took = worst_search(50_000);
        eprintln!("search, 50k songs: worst {took:?}");
        assert!(took.as_millis() < 16, "search took {took:?}");
    }

    #[test]
    #[ignore = "timing: run with cargo test --release -- --ignored --nocapture"]
    fn search_142_under_2ms() {
        let took = worst_search(142);
        eprintln!("search, 142 songs: worst {took:?}");
        assert!(took.as_micros() < 2000, "search took {took:?}");
    }
}
