//! Display names from messy filenames and tags. Display only: files are never renamed.

/// A song's display title and artist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanName {
    pub title: String,
    pub artist: Option<String>,
}

/// Phrases dropped anywhere in a name, longest first so "official music video" wins over "official video".
const JUNK: [&str; 8] = [
    "official music video",
    "official lyrics video",
    "official lyric video",
    "official video",
    "official audio",
    "official mv",
    "lyrics video",
    "lyric video",
];
/// Words that make a bracket group or `|` section junk when it holds nothing else.
const JUNK_WORDS: [&str; 16] = [
    "official", "music", "video", "audio", "lyric", "lyrics", "mv", "m/v", "visualizer", "visual", "vietsub", "pinyin",
    "1080p", "720p", "h264", "reup",
];
const DASHES: [char; 3] = ['-', '–', '—'];

/// Cleans a name for display. Tags win over the filename when there is a title tag.
pub fn clean_name(file_stem: &str, tag_title: Option<&str>, tag_artist: Option<&str>) -> CleanName {
    let tag_title = tag_title.map(str::trim).filter(|t| !t.is_empty());
    let tag_artist = tag_artist.map(clean_artist).filter(|a| !a.is_empty());
    let mut s = tag_title.unwrap_or(file_stem).replace('⧸', "/").replace('｜', "|");

    let youtube = tag_title.is_none() && strip_youtube_id(&mut s);
    remove_junk(&mut s);
    let s = tidy(&s);

    let mut parts = split_dashes(&s);
    while parts.len() > 1 && is_one_bracket_group(parts.last().unwrap()) {
        parts.pop();
    }
    let (title, artist) = match parts.len() {
        0 => (file_stem.trim().to_string(), tag_artist),
        1 => (parts.remove(0), tag_artist),
        _ => {
            // "Artist - Title - Artist": the uploader's name repeated at the end
            let repeated = parts.len() >= 3 && parts[0].to_lowercase() == parts[parts.len() - 1].to_lowercase();
            if repeated {
                parts.pop();
            }
            let n = parts.len();
            let matches = |p: &String| tag_artist.as_deref().is_some_and(|a| names_artist(p, a));
            let artist_first = if repeated || matches(&parts[0]) {
                true
            } else if matches(&parts[n - 1]) {
                false
            } else {
                youtube
            };
            // curated tags: an artist tag naming neither side wins, and the tag title stays whole
            let trusted = tag_title.is_some() && tag_artist.is_some() && !repeated && !matches(&parts[0]) && !matches(&parts[n - 1]);
            if trusted {
                (parts.join(" - "), tag_artist)
            } else {
                let artist = if artist_first { parts.remove(0) } else { parts.pop().unwrap() };
                (parts.join(" - "), Some(artist))
            }
        }
    };
    CleanName { title: unquote(title), artist }
}

/// "'Song'" → "Song" when one pair of quotes wraps the whole title ("'Say' 'Hi'" stays).
fn unquote(t: String) -> String {
    for (open, close) in [('\'', '\''), ('"', '"'), ('‘', '’'), ('“', '”')] {
        if let Some(inner) = t.strip_prefix(open).and_then(|r| r.strip_suffix(close)) {
            if !inner.is_empty() && !inner.contains(close) {
                return inner.trim().to_string();
            }
        }
    }
    t
}

/// "LyLy Official" → "LyLy", "Foo - Topic" → "Foo", "KeshiVEVO" → "Keshi".
fn clean_artist(a: &str) -> String {
    let a = a.trim();
    let a = a.strip_suffix(" - Topic").or_else(|| a.strip_suffix(" Official")).or_else(|| a.strip_suffix("VEVO")).unwrap_or(a);
    a.trim().to_string()
}

/// True when `side` is the artist, or lists the artist among several names ("Dab, Chilythoi").
fn names_artist(side: &str, artist: &str) -> bool {
    let (side, artist) = (side.to_lowercase(), artist.to_lowercase());
    side == artist
        || [" x ", " & ", " ft. ", " feat. "].iter().fold(side, |s, sep| s.replace(sep, ",")).split(',').any(|n| n.trim() == artist)
}

/// Cuts a trailing `-` + 11-character YouTube id (yt-dlp's default naming). Real ids mix digits and
/// capitals; requiring both keeps titles like "Song-Remixabcde" intact.
fn strip_youtube_id(s: &mut String) -> bool {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() < 13 {
        return false;
    }
    let id = &chars[chars.len() - 11..];
    let ok = chars[chars.len() - 12] == '-'
        && id.iter().all(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        && id.iter().any(|c| c.is_ascii_digit())
        && id.iter().any(|c| c.is_ascii_uppercase());
    if ok {
        *s = chars[..chars.len() - 12].iter().collect();
    }
    ok
}

/// Removes the JUNK phrases (whole words, any case), junk bracket groups, and trailing "MV"/"OFFICIAL" marks.
fn remove_junk(s: &mut String) {
    for phrase in JUNK {
        // ASCII lowercasing keeps byte offsets, so positions found in `lower` are valid in `s`.
        while let Some(at) = s.to_ascii_lowercase().find(phrase) {
            let end = at + phrase.len();
            let word_start = s[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
            let word_end = s[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
            if !(word_start && word_end) {
                break;
            }
            s.replace_range(at..end, " ");
        }
    }
    *s = remove_junk_groups(s);
    loop {
        let trimmed = s.trim_end();
        let rest = ["M/V", "MV", "OFFICIAL", "Official"]
            .iter()
            .find_map(|t| trimmed.strip_suffix(t))
            .filter(|r| r.is_empty() || r.ends_with(char::is_whitespace));
        match rest {
            Some(rest) => *s = rest.to_string(),
            None => break,
        }
    }
}

fn is_junk_words(s: &str) -> bool {
    s.split(|c: char| c.is_whitespace() || c == '+' || c == ',')
        .filter(|w| !w.is_empty())
        .all(|w| JUNK_WORDS.contains(&w.to_lowercase().as_str()))
}

/// Drops bracket groups that hold only junk words or nothing, and a "(1)" duplicate-download mark at the end.
fn remove_junk_groups(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        if let Some(end) = group_end(&chars, i) {
            let inner: String = chars[i + 1..end].iter().collect();
            let inner = inner.trim();
            let at_end = chars[end + 1..].iter().all(|c| c.is_whitespace());
            let dup_mark = at_end && inner.len() <= 2 && !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit());
            if is_junk_words(inner) || dup_mark {
                out.push(' ');
                i = end + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn closer(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '【' => Some('】'),
        _ => None,
    }
}

/// Index of the bracket that closes the one opened at `i`, if `i` opens one and it closes with the right kind.
fn group_end(chars: &[char], i: usize) -> Option<usize> {
    let close = closer(chars[i])?;
    let mut depth = 0;
    for (j, &c) in chars.iter().enumerate().skip(i) {
        if closer(c).is_some() {
            depth += 1;
        } else if matches!(c, ')' | ']' | '】') {
            depth -= 1;
            if depth == 0 {
                return (c == close).then_some(j);
            }
        }
    }
    None
}

/// Drops empty or junk `|` sections, collapses spaces, and trims separators off the ends.
fn tidy(s: &str) -> String {
    let joined = if s.contains('|') {
        s.split('|').map(str::trim).filter(|p| !is_junk_words(p)).collect::<Vec<_>>().join(" | ")
    } else {
        s.to_string()
    };
    let collapsed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.trim_matches(|c: char| c.is_whitespace() || c == '|' || c == '/' || DASHES.contains(&c)).to_string()
}

/// Splits on a dash that has whitespace on at least one side and isn't inside brackets.
fn split_dashes(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' | '【' => depth += 1,
            ')' | ']' | '】' => depth = (depth - 1).max(0),
            _ => {}
        }
        let spaced = (i > 0 && chars[i - 1].is_whitespace()) || chars.get(i + 1).is_some_and(|n| n.is_whitespace());
        if depth == 0 && DASHES.contains(&c) && spaced {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    parts.push(cur);
    parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// True for a part like "(DJ尤宏)": one bracket pair around everything.
fn is_one_bracket_group(p: &str) -> bool {
    let chars: Vec<char> = p.chars().collect();
    !chars.is_empty() && group_end(&chars, 0) == Some(chars.len() - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_clean() {
        #[rustfmt::skip]
        let cases: &[((&str, Option<&str>, Option<&str>), (&str, Option<&str>))] = &[
            (("BIGBANG - HARU HARU(하루하루) M⧸V-MzCbEdtNbJ0", None, None), ("HARU HARU(하루하루)", Some("BIGBANG"))),
            (("Dept- Van Gogh (Feat. Ashley Alisha) Official lyrics video-_EvjyXDGM5w", None, None), ("Van Gogh (Feat. Ashley Alisha)", Some("Dept"))),
            (("Lovey-Dovey (Lovey-Dovey) - T-Ara", Some("Lovey-Dovey (Lovey-Dovey)"), Some("T-Ara")), ("Lovey-Dovey (Lovey-Dovey)", Some("T-Ara"))),
            (("Đảo không người (無人之島) - 任然", Some("Đảo không người (無人之島) - 任然"), None), ("Đảo không người (無人之島)", Some("任然"))),
            (("24H  OFFICIAL MUSIC VIDEO   LYLY ft MAGAZINE - LyLy Official", Some("24H | OFFICIAL MUSIC VIDEO |  LYLY ft MAGAZINE"), Some("LyLy Official")), ("24H | LYLY ft MAGAZINE", Some("LyLy"))),
            (("Không đáng (不值得) - Mộng Phi Thuyền (梦飞船) - (DJ尤宏)", None, None), ("Không đáng (不值得)", Some("Mộng Phi Thuyền (梦飞船)"))),
            (("999 Doa Hong Remix", None, None), ("999 Doa Hong Remix", None)),
            (("Jumping Machine (跳楼机)", None, None), ("Jumping Machine (跳楼机)", None)),
            (("[달의 연인 - 보보경심 려 OST Part 6] 에픽하이 (EPIK HIGH) - 내 마음이 들리나요 Can You Hear My Heart (Feat. 이하이 LEE HI)-F_9pZv0wn9Q", None, None),
             ("내 마음이 들리나요 Can You Hear My Heart (Feat. 이하이 LEE HI)", Some("[달의 연인 - 보보경심 려 OST Part 6] 에픽하이 (EPIK HIGH)"))),
            (("3107-2 ｜ DuongG x NÂU x W⧸N ｜ OFFICIAL MV-AUz0JNWLt30", None, None), ("3107-2 | DuongG x NÂU x W/N", None)),
            // junk in brackets and in | sections goes, brackets included
            (("2. Da Key - GUrbane (Official Audio) - All Black Records", Some("2. Da Key - GUrbane (Official Audio)"), None), ("2. Da Key", Some("GUrbane"))),
            (("keshi - LIMBO (Visualizer) - KeshiVEVO", Some("keshi - LIMBO (Visualizer)"), Some("KeshiVEVO")), ("LIMBO", Some("keshi"))),
            (("VCT - VẾT MƯA  OFFICIAL - VCT", Some("VCT - VẾT MƯA | OFFICIAL"), Some("VCT")), ("VẾT MƯA", Some("VCT"))),
            (("Tìm Một Người Như Thế - Trungg I.U _ OFFICIAL - Chang", Some("Tìm Một Người Như Thế - Trungg I.U / OFFICIAL"), None), ("Tìm Một Người Như Thế", Some("Trungg I.U"))),
            (("Phu Quang - Chau Tham (浮光 - 周深)", Some("[Pinyin + Vietsub] Phù Quang - Châu Thâm (浮光 - 周深)"), None), ("Phù Quang", Some("Châu Thâm (浮光 - 周深)"))),
            (("TƯƠNG TƯ  CLOW X FLEPY (ft. DARKC)  Official Video - Clow (1080p, h264) (1)", None, None), ("TƯƠNG TƯ CLOW X FLEPY (ft. DARKC)", Some("Clow"))),
            // the tag artist is one of several names on a side
            (("Dab, Chilythoi - overtired - Dab", Some("Dab, Chilythoi - overtired"), Some("Dab")), ("overtired", Some("Dab, Chilythoi"))),
            // a tag artist that names neither side is trusted, and the tag title stays whole
            (("NST-2K26-LÀ TẠI AN SAI VOL 12-TRƯỜNG AN X THÁI LONG - Trường An", Some("NST 2K26 - LÀ TẠI AN SAI VOL 12"), Some("Trường An, Thái Long")),
             ("NST 2K26 - LÀ TẠI AN SAI VOL 12", Some("Trường An, Thái Long"))),
            (("NST 2K26 - KY NIEM GIAM CAM CHUNG TA - Gia Pon ( 炮 )", Some("NST 2K26 - KỶ NIỆM GIAM CẦM CHÚNG TA (FULL STYLE HL V3)"), Some("Gia Pon (炮)")),
             ("NST 2K26 - KỶ NIỆM GIAM CẦM CHÚNG TA (FULL STYLE HL V3)", Some("Gia Pon (炮)"))),
            // quotes wrapping the whole title go; quotes inside it stay
            (("LEE HI - '누구 없소 (NO ONE) (Feat. B.I of iKON)' M⧸V-GQqyCeKf8rw", None, None), ("누구 없소 (NO ONE) (Feat. B.I of iKON)", Some("LEE HI"))),
            (("'Say' 'Hi'", None, None), ("'Say' 'Hi'", None)),
            // "Artist - Title - Artist": the uploader repeated at the end
            (("WIMY - pages (Official Video) - WIMY (1080p, h264)", None, None), ("pages", Some("WIMY"))),
        ];
        for (i, ((stem, tag_title, tag_artist), (title, artist))) in cases.iter().enumerate() {
            let got = clean_name(stem, *tag_title, *tag_artist);
            assert_eq!((got.title.as_str(), got.artist.as_deref()), (*title, *artist), "case {i}: {stem}");
        }
    }
}
