use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub min: i64,
    pub max: i64,
}

impl Default for Range {
    fn default() -> Self {
        Range { min: i64::MIN, max: i64::MAX }
    }
}

impl Range {
    pub fn contains(&self, value: i64) -> bool {
        self.min <= value && value <= self.max
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Query {
    pub terms: Vec<String>,
    pub phrase: String,
    pub exts: Vec<String>,
    pub within: Vec<String>,
    pub dirs: Option<bool>,
    pub size: Range,
    pub modified: Range,
}

const PROGRAM: &[&str] = &["exe", "lnk", "msi", "bat", "cmd", "ps1", "appref-ms", "url"];

pub(crate) fn is_program(ext: &[u8]) -> bool {
    PROGRAM.iter().any(|program| program.as_bytes() == ext)
}

fn group_exts(group: &str) -> Option<&'static [&'static str]> {
    Some(match group {
        "app" | "program" | "exe" => PROGRAM,
        "image" | "img" | "picture" => &[
            "png", "jpg", "jpeg", "gif", "bmp", "webp", "svg", "ico", "tif", "tiff", "heic", "avif", "raw", "psd",
        ],
        "video" => &["mp4", "mkv", "avi", "mov", "wmv", "webm", "flv", "m4v", "mpg", "mpeg"],
        "audio" | "music" => &["mp3", "wav", "flac", "aac", "ogg", "m4a", "wma", "opus"],
        "doc" | "document" => &[
            "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "txt", "md", "csv", "epub",
        ],
        "archive" | "zip" => &["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "zst", "iso", "cab"],
        "code" => &[
            "rs", "py", "js", "ts", "tsx", "jsx", "c", "h", "cpp", "hpp", "cs", "java", "go", "rb", "php", "lua", "json",
            "toml", "yaml", "yml", "html", "css", "sh", "sql",
        ],
        _ => return None,
    })
}

impl Query {
    pub fn parse(input: &str) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        Self::parse_at(input, now)
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
            && self.exts.is_empty()
            && self.within.is_empty()
            && self.dirs.is_none()
            && self.size == Range::default()
            && self.modified == Range::default()
    }

    fn parse_at(input: &str, now: i64) -> Self {
        let mut query = Query::default();
        for token in tokens(&input.to_lowercase()) {
            let is_filter = token.split_once(':').is_some_and(|(key, value)| query.apply_filter(key, value, now));
            if is_filter {
                continue;
            }
            if let Some(ext) = token.strip_prefix("*.") {
                query.exts.push(ext.to_string());
            } else if token.contains(['\\', '/']) {
                query.within.push(token);
            } else {
                query.terms.push(token);
            }
        }
        query.phrase = query.terms.join(" ");
        query
    }

    fn apply_filter(&mut self, key: &str, value: &str, now: i64) -> bool {
        match key {
            "ext" => self.exts.extend(
                value.split(',').map(|ext| ext.trim().trim_start_matches('.').to_string()).filter(|ext| !ext.is_empty()),
            ),
            "type" => match value {
                "folder" | "dir" => self.dirs = Some(true),
                "file" => self.dirs = Some(false),
                group => match group_exts(group) {
                    Some(exts) => self.exts.extend(exts.iter().map(|ext| ext.to_string())),
                    None => return false,
                },
            },
            "in" if !value.is_empty() => self.within.push(value.to_string()),
            "size" => match comparison(value, bytes) {
                Some(('<', amount)) => self.size.max = amount,
                Some((_, amount)) => self.size.min = amount,
                None => return false,
            },
            "modified" | "dm" => match comparison(value, seconds) {
                Some(('>', age)) => self.modified.max = now - age,
                Some((_, age)) => self.modified.min = now - age,
                None => return false,
            },
            _ => return false,
        }
        true
    }
}

fn tokens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in input.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn comparison(value: &str, unit: fn(f64, &str) -> Option<i64>) -> Option<(char, i64)> {
    let op = value.chars().next().filter(|c| matches!(c, '<' | '>')).unwrap_or('=');
    let rest = value.trim_start_matches(['<', '>', '=']);
    let split = rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len());
    let number: f64 = rest[..split].parse().ok()?;
    Some((op, unit(number, &rest[split..])?))
}

fn bytes(number: f64, unit: &str) -> Option<i64> {
    let scale = match unit {
        "" | "b" => 1u64,
        "kb" | "k" => 1 << 10,
        "mb" | "m" => 1 << 20,
        "gb" | "g" => 1 << 30,
        "tb" | "t" => 1 << 40,
        _ => return None,
    };
    Some((number * scale as f64) as i64)
}

fn seconds(number: f64, unit: &str) -> Option<i64> {
    let scale = match unit {
        "h" => 3_600,
        "" | "d" => 86_400,
        "w" => 604_800,
        "mo" => 2_592_000,
        "y" => 31_536_000,
        _ => return None,
    };
    Some((number * scale as f64) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_terms_and_filters() {
        let q = Query::parse_at(
            r#"Chrome "Two Words" ext:.exe,lnk size:>1mb modified:<7d in:Program *.pdf src\main type:folder"#,
            1_000_000,
        );
        assert_eq!(q.terms, ["chrome", "two words"]);
        assert_eq!(q.phrase, "chrome two words");
        assert_eq!(q.exts, ["exe", "lnk", "pdf"]);
        assert_eq!(q.within, ["program", r"src\main"]);
        assert_eq!(q.dirs, Some(true));
        assert_eq!(q.size, Range { min: 1 << 20, max: i64::MAX });
        assert_eq!(q.modified, Range { min: 1_000_000 - 7 * 86_400, max: i64::MAX });
    }

    #[test]
    fn unknown_filters_become_terms() {
        let q = Query::parse_at("c:foo type:nonsense size:huge", 0);
        assert_eq!(q.terms, ["c:foo", "type:nonsense", "size:huge"]);
        assert!(Query::parse_at("   ", 0).is_empty());
        assert_eq!(Query::parse_at("type:image", 0).exts.len(), 14);
        assert_eq!(Query::parse_at("size:<10kb modified:>1y", 100).size.max, 10 << 10);
        assert_eq!(Query::parse_at("modified:>1y", 100).modified.max, 100 - 31_536_000);
    }
}
