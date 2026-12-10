use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::OnceLock;

const COMMON_MISSPELLINGS: &[(&str, &str)] = &[
    ("accomodate", "accommodate"),
    ("accesibility", "accessibility"),
    ("acheive", "achieve"),
    ("adress", "address"),
    ("alot", "a lot"),
    ("amature", "amateur"),
    ("arguement", "argument"),
    ("becasue", "because"),
    ("becuase", "because"),
    ("begining", "beginning"),
    ("beleive", "believe"),
    ("brower", "browser"),
    ("browsr", "browser"),
    ("buisness", "business"),
    ("calender", "calendar"),
    ("cemetary", "cemetery"),
    ("changable", "changeable"),
    ("collectable", "collectible"),
    ("colum", "column"),
    ("commited", "committed"),
    ("completly", "completely"),
    ("concious", "conscious"),
    ("consious", "conscious"),
    ("curiousity", "curiosity"),
    ("definately", "definitely"),
    ("definitly", "definitely"),
    ("diffrent", "different"),
    ("dilema", "dilemma"),
    ("dissapear", "disappear"),
    ("dissapoint", "disappoint"),
    ("embarass", "embarrass"),
    ("enviroment", "environment"),
    ("existance", "existence"),
    ("experiance", "experience"),
    ("familar", "familiar"),
    ("finaly", "finally"),
    ("foriegn", "foreign"),
    ("freind", "friend"),
    ("gaurd", "guard"),
    ("goverment", "government"),
    ("grammer", "grammar"),
    ("greatful", "grateful"),
    ("guarentee", "guarantee"),
    ("happend", "happened"),
    ("harrass", "harass"),
    ("helo", "hello"),
    ("immediatly", "immediately"),
    ("independant", "independent"),
    ("inteligence", "intelligence"),
    ("intresting", "interesting"),
    ("knowlege", "knowledge"),
    ("langauge", "language"),
    ("libary", "library"),
    ("lisence", "license"),
    ("maintenence", "maintenance"),
    ("millenium", "millennium"),
    ("mispell", "misspell"),
    ("mispelled", "misspelled"),
    ("mispelling", "misspelling"),
    ("mispeled", "misspelled"),
    ("necesary", "necessary"),
    ("neccessary", "necessary"),
    ("noticable", "noticeable"),
    ("ocasion", "occasion"),
    ("occured", "occurred"),
    ("occurence", "occurrence"),
    ("parliment", "parliament"),
    ("peice", "piece"),
    ("persistant", "persistent"),
    ("posession", "possession"),
    ("prefered", "preferred"),
    ("priviledge", "privilege"),
    ("probaly", "probably"),
    ("publically", "publicly"),
    ("realy", "really"),
    ("recieve", "receive"),
    ("recieved", "received"),
    ("recomend", "recommend"),
    ("refered", "referred"),
    ("religous", "religious"),
    ("rember", "remember"),
    ("rythm", "rhythm"),
    ("schedual", "schedule"),
    ("seperate", "separate"),
    ("seperated", "separated"),
    ("sheild", "shield"),
    ("sheilds", "shields"),
    ("similiar", "similar"),
    ("speach", "speech"),
    ("speling", "spelling"),
    ("succesful", "successful"),
    ("sucess", "success"),
    ("suprise", "surprise"),
    ("tatoo", "tattoo"),
    ("teh", "the"),
    ("therefor", "therefore"),
    ("thier", "their"),
    ("threshhold", "threshold"),
    ("tommorow", "tomorrow"),
    ("tomorow", "tomorrow"),
    ("tounge", "tongue"),
    ("translater", "translator"),
    ("truely", "truly"),
    ("untill", "until"),
    ("vacum", "vacuum"),
    ("wether", "whether"),
    ("wierd", "weird"),
    ("writting", "writing"),
    ("wrold", "world"),
];

const EXTRA_VALID_WORDS: &[&str] = &[
    "accessibility",
    "adblock",
    "autofill",
    "bing",
    "bookmark",
    "bookmarks",
    "brave",
    "browser",
    "browsers",
    "chromium",
    "clipboard",
    "css",
    "custom",
    "dark",
    "default",
    "download",
    "downloads",
    "dropdown",
    "duckduckgo",
    "easylist",
    "email",
    "emails",
    "favicon",
    "favicons",
    "filipino",
    "firefox",
    "font",
    "fonts",
    "frosted",
    "github",
    "gmail",
    "google",
    "gtk",
    "html",
    "http",
    "https",
    "hyprland",
    "incognito",
    "javascript",
    "json",
    "keyring",
    "libretranslate",
    "linux",
    "localhost",
    "macos",
    "markdown",
    "misspell",
    "misspelled",
    "misspelling",
    "nimble",
    "offline",
    "omnibox",
    "online",
    "password",
    "passwords",
    "pdf",
    "pdfs",
    "pinterest",
    "plugin",
    "plugins",
    "popup",
    "popups",
    "privacy",
    "rust",
    "safari",
    "screenshot",
    "screenshots",
    "scrollbar",
    "settings",
    "shield",
    "shields",
    "sidebar",
    "spellcheck",
    "spellchecker",
    "squiggly",
    "stylesheet",
    "tab",
    "tabs",
    "tagalog",
    "tauri",
    "telemetry",
    "toolbar",
    "tracker",
    "trackers",
    "translate",
    "translation",
    "typescript",
    "ui",
    "url",
    "urls",
    "username",
    "ux",
    "viewport",
    "wallpaper",
    "wallpapers",
    "wayland",
    "webapp",
    "webkit",
    "webkitgtk",
    "webpage",
    "webpages",
    "website",
    "websites",
    "webview",
    "webviews",
    "wifi",
    "workspace",
    "workspaces",
    "youtube",
    // Common everyday words & contractions guaranteed even without /usr/share/dict
    "about",
    "after",
    "again",
    "all",
    "also",
    "and",
    "another",
    "any",
    "are",
    "aren",
    "because",
    "been",
    "before",
    "between",
    "both",
    "but",
    "can",
    "cannot",
    "change",
    "check",
    "clear",
    "click",
    "close",
    "color",
    "come",
    "copy",
    "could",
    "couldn",
    "create",
    "data",
    "definitely",
    "delete",
    "did",
    "didn",
    "different",
    "does",
    "doesn",
    "don",
    "done",
    "edit",
    "enable",
    "english",
    "enter",
    "even",
    "example",
    "file",
    "files",
    "filter",
    "filters",
    "find",
    "first",
    "fix",
    "for",
    "from",
    "get",
    "glass",
    "good",
    "great",
    "had",
    "has",
    "hasn",
    "have",
    "haven",
    "hello",
    "help",
    "here",
    "highlight",
    "history",
    "home",
    "how",
    "image",
    "images",
    "into",
    "isn",
    "its",
    "just",
    "keep",
    "know",
    "language",
    "languages",
    "last",
    "legal",
    "light",
    "like",
    "line",
    "link",
    "links",
    "list",
    "local",
    "look",
    "make",
    "menu",
    "mode",
    "more",
    "most",
    "move",
    "name",
    "need",
    "never",
    "new",
    "next",
    "not",
    "now",
    "one",
    "only",
    "open",
    "option",
    "options",
    "other",
    "our",
    "out",
    "page",
    "pages",
    "paste",
    "people",
    "performance",
    "please",
    "policy",
    "preview",
    "private",
    "quick",
    "read",
    "really",
    "receive",
    "remove",
    "replace",
    "reset",
    "right",
    "rule",
    "rules",
    "same",
    "save",
    "search",
    "see",
    "select",
    "separate",
    "set",
    "should",
    "shouldn",
    "show",
    "site",
    "sites",
    "size",
    "sleep",
    "some",
    "spelling",
    "start",
    "still",
    "style",
    "styles",
    "switch",
    "system",
    "take",
    "terms",
    "text",
    "than",
    "that",
    "the",
    "their",
    "them",
    "then",
    "there",
    "these",
    "they",
    "thing",
    "think",
    "this",
    "time",
    "toggle",
    "top",
    "try",
    "two",
    "type",
    "update",
    "use",
    "user",
    "using",
    "very",
    "view",
    "want",
    "was",
    "wasn",
    "way",
    "well",
    "were",
    "weren",
    "what",
    "when",
    "where",
    "which",
    "while",
    "who",
    "will",
    "window",
    "windows",
    "with",
    "without",
    "won",
    "word",
    "words",
    "work",
    "works",
    "world",
    "would",
    "wouldn",
    "write",
    "you",
    "your",
];

struct SpellDictionary {
    words: HashSet<String>,
    common_fixes: HashMap<&'static str, &'static str>,
}

static DICTIONARY: OnceLock<SpellDictionary> = OnceLock::new();

fn dictionary() -> &'static SpellDictionary {
    DICTIONARY.get_or_init(|| {
        let mut words = HashSet::with_capacity(60_000);
        let dict_paths = [
            "/usr/share/dict/words",
            "/usr/share/dict/american-english",
            "/usr/share/dict/british-english",
            "/usr/share/dict/cracklib-small",
        ];
        for path in dict_paths {
            if let Ok(contents) = fs::read_to_string(path) {
                for line in contents.lines() {
                    let trimmed = line.trim();
                    if trimmed.len() >= 2
                        && trimmed.len() <= 32
                        && trimmed.bytes().all(|b| b.is_ascii_alphabetic())
                    {
                        words.insert(trimmed.to_ascii_lowercase());
                    }
                }
                if words.len() >= 20_000 {
                    break;
                }
            }
        }
        for &word in EXTRA_VALID_WORDS {
            words.insert(word.to_string());
        }
        let mut common_fixes = HashMap::with_capacity(COMMON_MISSPELLINGS.len());
        for &(wrong, right) in COMMON_MISSPELLINGS {
            common_fixes.insert(wrong, right);
            if right.bytes().all(|b| b.is_ascii_alphabetic()) {
                words.insert(right.to_string());
            }
        }
        SpellDictionary {
            words,
            common_fixes,
        }
    })
}

fn is_candidate_word(word: &str) -> bool {
    let trimmed = word.trim();
    if trimmed.len() < 2 || trimmed.len() > 32 {
        return false;
    }
    // Skip ALL-CAPS acronyms (e.g. HTML, API, GPU) and words with digits.
    if trimmed.len() >= 2 && trimmed.bytes().all(|b| b.is_ascii_uppercase()) {
        return false;
    }
    let stripped = trimmed.trim_matches('\'');
    if stripped.len() < 2 {
        return false;
    }
    stripped
        .bytes()
        .all(|b| b.is_ascii_alphabetic() || b == b'\'')
}

fn contains_with_inflections(dict: &SpellDictionary, lower: &str) -> bool {
    if dict.words.contains(lower) {
        return true;
    }
    // Check contraction base (e.g. "browser's", "don't", "it's")
    if let Some((left, right)) = lower.split_once('\'')
        && matches!(right, "s" | "t" | "re" | "ve" | "ll" | "d" | "m")
        && (left.len() == 1 || dict.words.contains(left))
    {
        return true;
    }
    // Common productive English suffixes not always listed separately in smaller dictionaries
    if let Some(stem) = lower.strip_suffix("ing")
        && stem.len() >= 3
        && (dict.words.contains(stem) || dict.words.contains(&format!("{stem}e")))
    {
        return true;
    }
    if let Some(stem) = lower.strip_suffix("ed")
        && stem.len() >= 3
        && (dict.words.contains(stem) || dict.words.contains(&format!("{stem}e")))
    {
        return true;
    }
    if let Some(stem) = lower.strip_suffix("ies")
        && stem.len() >= 2
        && dict.words.contains(&format!("{stem}y"))
    {
        return true;
    }
    if let Some(stem) = lower.strip_suffix("es")
        && stem.len() >= 3
        && dict.words.contains(stem)
    {
        return true;
    }
    if let Some(stem) = lower.strip_suffix('s')
        && stem.len() >= 3
        && dict.words.contains(stem)
    {
        return true;
    }
    if let Some(stem) = lower.strip_suffix("ly")
        && stem.len() >= 3
        && dict.words.contains(stem)
    {
        return true;
    }
    false
}

pub fn is_misspelled(word: &str) -> bool {
    if !is_candidate_word(word) {
        return false;
    }
    let dict = dictionary();
    let lower = word.trim().trim_matches('\'').to_ascii_lowercase();
    if dict.common_fixes.contains_key(lower.as_str()) {
        return true;
    }
    !contains_with_inflections(dict, &lower)
}

pub fn find_misspelled(words: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for word in words {
        if seen.insert(word.as_str()) && is_misspelled(word) {
            out.push(word.clone());
        }
    }
    out
}

fn edit1_candidates(word: &str) -> Vec<String> {
    let bytes = word.as_bytes();
    let n = bytes.len();
    let mut out = Vec::with_capacity(n * 54 + 26);

    // Deletions
    for i in 0..n {
        let mut s = String::with_capacity(n - 1);
        s.push_str(&word[..i]);
        s.push_str(&word[i + 1..]);
        out.push(s);
    }
    // Adjacent transpositions
    for i in 0..n.saturating_sub(1) {
        let mut b = bytes.to_vec();
        b.swap(i, i + 1);
        if let Ok(s) = String::from_utf8(b) {
            out.push(s);
        }
    }
    // Single-letter replacements
    for i in 0..n {
        for ch in b'a'..=b'z' {
            if bytes[i] == ch {
                continue;
            }
            let mut b = bytes.to_vec();
            b[i] = ch;
            if let Ok(s) = String::from_utf8(b) {
                out.push(s);
            }
        }
    }
    // Single-letter insertions
    for i in 0..=n {
        for ch in b'a'..=b'z' {
            let mut s = String::with_capacity(n + 1);
            s.push_str(&word[..i]);
            s.push(ch as char);
            s.push_str(&word[i..]);
            out.push(s);
        }
    }
    out
}

fn match_casing(original: &str, replacement: &str) -> String {
    let orig = original.trim();
    if orig.len() >= 2 && orig.bytes().all(|b| b.is_ascii_uppercase()) {
        return replacement.to_ascii_uppercase();
    }
    let mut chars = orig.chars();
    if let Some(first) = chars.next()
        && first.is_ascii_uppercase()
        && chars.all(|c| !c.is_ascii_uppercase())
    {
        let mut out = String::with_capacity(replacement.len());
        let mut rep = replacement.chars();
        if let Some(rf) = rep.next() {
            out.push(rf.to_ascii_uppercase());
            out.extend(rep);
        }
        return out;
    }
    replacement.to_string()
}

pub fn suggest(word: &str, max_results: usize) -> Vec<String> {
    if max_results == 0 || !is_misspelled(word) {
        return Vec::new();
    }
    let dict = dictionary();
    let lower = word.trim().trim_matches('\'').to_ascii_lowercase();
    let mut ranked: Vec<(u8, i32, String)> = Vec::new();
    let mut seen = HashSet::new();

    if let Some(&exact) = dict.common_fixes.get(lower.as_str()) {
        seen.insert(exact.to_string());
        ranked.push((0, 0, exact.to_string()));
    }

    let first_byte = lower.as_bytes().first().copied();
    let e1 = edit1_candidates(&lower);
    for cand in &e1 {
        if cand.len() >= 2 && dict.words.contains(cand) && seen.insert(cand.clone()) {
            let same_first = i32::from(cand.as_bytes().first().copied() != first_byte);
            let len_diff = (cand.len() as i32 - lower.len() as i32).abs();
            ranked.push((1, same_first * 10 + len_diff, cand.clone()));
        }
    }

    // If edit-1 didn't fill max_results, search edit-2 via deletions + transpositions (fast & high recall)
    if ranked.len() < max_results && lower.len() <= 20 {
        let seed_limit = (lower.len() * 2).min(e1.len());
        for seed in &e1[..seed_limit] {
            for cand in edit1_candidates(seed) {
                if cand.len() >= 2 && dict.words.contains(&cand) && seen.insert(cand.clone()) {
                    let same_first = i32::from(cand.as_bytes().first().copied() != first_byte);
                    let len_diff = (cand.len() as i32 - lower.len() as i32).abs();
                    ranked.push((2, same_first * 10 + len_diff, cand));
                }
            }
            if ranked.len() >= max_results * 4 {
                break;
            }
        }
    }

    ranked.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    ranked
        .into_iter()
        .take(max_results)
        .map(|(_, _, s)| match_casing(word, &s))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_misspelled_words_and_returns_accurate_suggestions() {
        assert!(is_misspelled("mispelled"));
        let suggestions = suggest("mispelled", 3);
        assert_eq!(suggestions.first().map(String::as_str), Some("misspelled"));

        assert!(is_misspelled("Recieve"));
        assert_eq!(
            suggest("Recieve", 3).first().map(String::as_str),
            Some("Receive")
        );

        assert!(!is_misspelled("browser"));
        assert!(!is_misspelled("definitely"));
        assert!(!is_misspelled("HTML"));
        assert!(suggest("definitely", 3).is_empty());
    }

    #[test]
    fn batch_check_returns_only_misspelled_unique_words() {
        let input = vec![
            "hello".to_string(),
            "wrold".to_string(),
            "mispelled".to_string(),
            "wrold".to_string(),
            "browser".to_string(),
        ];
        let bad = find_misspelled(&input);
        assert_eq!(bad, vec!["wrold".to_string(), "mispelled".to_string()]);
    }
}
