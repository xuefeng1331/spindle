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
        n => {
            let matches = |p: &String| tag_artist.as_deref().is_some_and(|a| a.to_lowercase() == p.to_lowercase());
            let artist_first = if matches(&parts[0]) {
                true
            } else if matches(&parts[n - 1]) {
                false
            } else {
                youtube
            };
            let artist = if artist_first { parts.remove(0) } else { parts.pop().unwrap() };
            (parts.join(" - "), Some(artist))
        }
    };
    CleanName { title, artist }
}

/// "LyLy Official" → "LyLy", "Foo - Topic" → "Foo".
fn clean_artist(a: &str) -> String {
    let a = a.trim();
    let a = a.strip_suffix(" - Topic").or_else(|| a.strip_suffix(" Official")).unwrap_or(a);
    a.trim().to_string()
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

/// Removes the JUNK phrases (whole words, any case) and a trailing "M/V" or "MV".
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
    let trimmed = s.trim_end();
    for token in ["M/V", "MV"] {
        if let Some(rest) = trimmed.strip_suffix(token) {
            if rest.is_empty() || rest.ends_with(char::is_whitespace) {
                *s = rest.to_string();
                return;
            }
        }
    }
}

/// Drops empty `|` sections, collapses spaces, and trims separators off the ends.
fn tidy(s: &str) -> String {
    let joined = if s.contains('|') {
        s.split('|').map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" | ")
    } else {
        s.to_string()
    };
    let collapsed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.trim_matches(|c: char| c.is_whitespace() || c == '|' || DASHES.contains(&c)).to_string()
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
    let close = match p.chars().next() {
        Some('(') => ')',
        Some('[') => ']',
        Some('【') => '】',
        _ => return false,
    };
    let mut depth = 0;
    for (i, c) in p.char_indices() {
        match c {
            '(' | '[' | '【' => depth += 1,
            ')' | ']' | '】' => {
                depth -= 1;
                if depth == 0 {
                    return c == close && i + c.len_utf8() == p.len();
                }
            }
            _ => {}
        }
    }
    false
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
            (("Đảo không người (無人之島) - 任然", Some("Đảo không người (無人之島) - 任然"), Some("jasming")), ("Đảo không người (無人之島)", Some("任然"))),
            (("24H  OFFICIAL MUSIC VIDEO   LYLY ft MAGAZINE - LyLy Official", Some("24H | OFFICIAL MUSIC VIDEO |  LYLY ft MAGAZINE"), Some("LyLy Official")), ("24H | LYLY ft MAGAZINE", Some("LyLy"))),
            (("Không đáng (不值得) - Mộng Phi Thuyền (梦飞船) - (DJ尤宏)", None, None), ("Không đáng (不值得)", Some("Mộng Phi Thuyền (梦飞船)"))),
            (("999 Doa Hong Remix", None, None), ("999 Doa Hong Remix", None)),
            (("Jumping Machine (跳楼机)", None, None), ("Jumping Machine (跳楼机)", None)),
            (("[달의 연인 - 보보경심 려 OST Part 6] 에픽하이 (EPIK HIGH) - 내 마음이 들리나요 Can You Hear My Heart (Feat. 이하이 LEE HI)-F_9pZv0wn9Q", None, None),
             ("내 마음이 들리나요 Can You Hear My Heart (Feat. 이하이 LEE HI)", Some("[달의 연인 - 보보경심 려 OST Part 6] 에픽하이 (EPIK HIGH)"))),
            (("3107-2 ｜ DuongG x NÂU x W⧸N ｜ OFFICIAL MV-AUz0JNWLt30", None, None), ("3107-2 | DuongG x NÂU x W/N", None)),
        ];
        for (i, ((stem, tag_title, tag_artist), (title, artist))) in cases.iter().enumerate() {
            let got = clean_name(stem, *tag_title, *tag_artist);
            assert_eq!((got.title.as_str(), got.artist.as_deref()), (*title, *artist), "case {i}: {stem}");
        }
    }
}
