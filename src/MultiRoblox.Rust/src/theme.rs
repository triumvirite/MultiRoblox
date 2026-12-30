use crate::Result;
use serde_json::Value;
use std::{fs, path::Path};

const COLORS: [(&str, u32, u32); 11] = [
    ("BgColor", 0x111722, 0xf2f5f9),
    ("SurfaceColor", 0x192232, 0xffffff),
    ("Surface2Color", 0x222e41, 0xffffff),
    ("BorderColor", 0x2b3a52, 0xdfe8f6),
    ("TextColor", 0xebf1fa, 0x142642),
    ("SubtleTextColor", 0xa1b7d6, 0x496084),
    ("AccentColor", 0x2563cf, 0x2563cf),
    ("AccentTextColor", 0xffffff, 0xffffff),
    ("OkColor", 0x6de5be, 0x00755c),
    ("WarnColor", 0xffd785, 0x965700),
    ("DangerColor", 0xffb7b9, 0xa82121),
];

#[derive(Clone, Copy)]
pub struct Theme([u32; 11]);

pub fn names(root: &Path) -> Vec<String> {
    let mut list = vec!["Dark".to_owned(), "Light".to_owned()];
    for entry in fs::read_dir(root.join("themes"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
            && path.is_file()
        {
            if let Some(name) = path.file_stem().and_then(|s| s.to_str()) {
                if !list.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                    list.push(name.into());
                }
            }
        }
    }
    list[2..].sort();
    list
}

fn parse(text: &str) -> Option<u32> {
    let digits = text.trim().strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        3 | 4 => Some(((value & 0xf00) << 8 | (value & 0xf0) << 4 | value & 15) * 17),
        6 | 8 => Some(value & 0xffffff),
        _ => None,
    }
}

impl Theme {
    pub fn builtin(light: bool) -> Self {
        Self(COLORS.map(|(_, dark, pale)| if light { pale } else { dark }))
    }
    pub fn load(root: &Path, name: &str) -> Result<Self> {
        if matches!(name, "Dark" | "Light" | "") {
            return Ok(Self::builtin(name == "Light"));
        }
        if !names(root).iter().any(|n| n == name) {
            return Err("Theme file not found.".into());
        }
        let bytes = fs::read(root.join("themes").join(format!("{name}.json")))
            .map_err(|e| e.to_string())?;
        let obj: Value =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .map_err(|e| e.to_string())?;
        let map = obj.as_object().ok_or("Expected a JSON color map.")?;
        let mut theme = Self::builtin(false);
        for (i, (key, _, _)) in COLORS.iter().enumerate() {
            if let Some(v) = map.get(*key) {
                theme.0[i] = v
                    .as_str()
                    .and_then(parse)
                    .ok_or_else(|| format!("Use a hex color for {key}."))?;
            }
        }
        Ok(theme)
    }
    pub fn dark(self) -> bool {
        let bg = self.0[0];
        (bg >> 16) * 299 + ((bg >> 8) & 255) * 587 + (bg & 255) * 114 < 128000
    }
    pub fn color(self, key: &str) -> u32 {
        let rgb = self.0[COLORS.iter().position(|c| c.0 == key).unwrap()];
        ((rgb & 255) << 16) | (rgb & 0xff00) | (rgb >> 16)
    }
}

#[test]
fn custom_colors_and_invalid_theme() {
    let root = std::env::temp_dir().join(crate::store::guid());
    let dir = root.join("themes");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("Sky.json"),
        r##"{"AccentColor":"#abc","BgColor":"#FFFDFDFD"}"##,
    )
    .unwrap();
    let t = Theme::load(&root, "Sky").unwrap();
    assert!(!t.dark());
    assert_eq!(t.color("AccentColor"), 0xccbbaa);
    assert_eq!(
        t.color("TextColor"),
        Theme::builtin(false).color("TextColor")
    );
    assert!(Theme::load(&root, "../Sky").is_err());
    assert_eq!(parse("#é0000"), None);
    fs::remove_dir_all(root).unwrap();
}
