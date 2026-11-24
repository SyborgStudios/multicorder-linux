//! System fonts through fontconfig (`fc-match`), for the interface and for titles in the picture.
//! Linux has no one system font: whatever the desktop configured for "sans-serif" is it.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct FontFile {
    pub path: PathBuf,
    /// Face inside a collection file (.ttc)
    pub index: u32,
    pub family: String,
}

/// The font fontconfig picks for a pattern such as `sans-serif:bold` or `monospace`.
pub fn find(pattern: &str) -> Option<FontFile> {
    let out = std::process::Command::new("fc-match").args(["-f", "%{file}\t%{index}\t%{family}", pattern]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse(&String::from_utf8_lossy(&out.stdout))
}

fn parse(line: &str) -> Option<FontFile> {
    let mut parts = line.trim_end_matches('\n').split('\t');
    let path = PathBuf::from(parts.next().filter(|p| !p.is_empty())?);
    let index = parts.next().and_then(|i| i.parse().ok()).unwrap_or(0);
    let family = parts.next().unwrap_or_default().to_string();
    Some(FontFile { path, index, family })
}

/// The first of these families that is really installed (fontconfig otherwise answers with its
/// default font, whatever was asked). `style`: "" or e.g. "bold".
pub fn find_family(families: &[&str], style: &str) -> Option<FontFile> {
    families.iter().find_map(|name| {
        let pattern = if style.is_empty() { name.to_string() } else { format!("{name}:{style}") };
        find(&pattern).filter(|f| f.family.to_lowercase().contains(&name.to_lowercase()))
    })
}

/// Last resort without fontconfig: fonts that nearly every distribution ships.
pub fn fallback(bold: bool) -> Option<FontFile> {
    let names: &[&str] = if bold {
        &["dejavu/DejaVuSans-Bold.ttf", "TTF/DejaVuSans-Bold.ttf", "liberation/LiberationSans-Bold.ttf", "truetype/dejavu/DejaVuSans-Bold.ttf", "noto/NotoSans-Bold.ttf"]
    } else {
        &["dejavu/DejaVuSans.ttf", "TTF/DejaVuSans.ttf", "liberation/LiberationSans-Regular.ttf", "truetype/dejavu/DejaVuSans.ttf", "noto/NotoSans-Regular.ttf"]
    };
    names.iter().map(|n| PathBuf::from("/usr/share/fonts").join(n)).find(|p| p.is_file()).map(|path| FontFile { path, index: 0, family: String::new() })
}

/// File contents and face index of the font for a pattern.
pub fn load(pattern: &str) -> Option<(Vec<u8>, u32)> {
    let file = find(pattern).or_else(|| fallback(pattern.contains("bold")))?;
    Some((std::fs::read(&file.path).ok()?, file.index))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fc_match_lines_are_read() {
        let f = parse("/usr/share/fonts/noto/NotoSansCJK-Regular.ttc\t2\tNoto Sans CJK JP,Noto Sans CJK JP Regular\n").unwrap();
        assert_eq!(f.path, PathBuf::from("/usr/share/fonts/noto/NotoSansCJK-Regular.ttc"));
        assert_eq!(f.index, 2);
        assert!(f.family.starts_with("Noto Sans CJK JP"));
        assert_eq!(parse(""), None);
    }
}
