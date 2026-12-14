//! Gabarits de nommage (`{title} ({year})`, `{track:02} - {title}`) et
//! sanitisation des chemins produits.

use std::collections::HashMap;
use std::path::PathBuf;

/// Longueur maximale d'un composant de chemin, en octets (ext4, btrfs…).
const MAX_COMPONENT: usize = 255;

/// Variables d'un gabarit. Une valeur vide équivaut à une variable absente.
#[derive(Debug, Default, Clone)]
pub struct Vars(HashMap<String, String>);

impl Vars {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: &str, value: impl ToString) -> &mut Self {
        self.0.insert(key.to_string(), value.to_string());
        self
    }

    pub fn set_opt(&mut self, key: &str, value: Option<impl ToString>) -> &mut Self {
        if let Some(v) = value {
            self.set(key, v);
        }
        self
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.trim().is_empty())
    }
}

/// Rend `template` en chemin relatif. Les `/` du gabarit séparent les dossiers ;
/// ceux des valeurs sont remplacés. `extension` (sans point) est ajoutée au
/// dernier composant si fournie.
pub fn render(template: &str, vars: &Vars, extension: Option<&str>) -> PathBuf {
    let expanded = expand(template, vars);
    let mut parts: Vec<String> = expanded
        .split('/')
        .map(clean_component)
        .filter(|c| !c.is_empty())
        .collect();
    if parts.is_empty() {
        parts.push("Sans titre".to_string());
    }
    let mut path = PathBuf::new();
    let last = parts.len() - 1;
    for (i, part) in parts.into_iter().enumerate() {
        if i == last {
            if let Some(ext) = extension {
                let ext_len = ext.len() + 1;
                let stem = truncate_bytes(&part, MAX_COMPONENT.saturating_sub(ext_len));
                let file = format!("{stem}.{ext}");
                path.push(if cfg!(windows) {
                    windows_safe(&file)
                } else {
                    file
                });
                continue;
            }
        }
        let part = truncate_bytes(&part, MAX_COMPONENT);
        path.push(if cfg!(windows) {
            windows_safe(&part)
        } else {
            part
        });
    }
    path
}

fn expand(template: &str, vars: &Vars) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let spec = &after[..end];
        let (name, fmt) = spec.split_once(':').unwrap_or((spec, ""));
        if let Some(value) = vars.get(name.trim()) {
            out.push_str(&format_value(&sanitize_value(value), fmt));
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// `fmt` de la forme `0N` : remplissage par des zéros sur N chiffres.
fn format_value(value: &str, fmt: &str) -> String {
    if let Some(width) = fmt.strip_prefix('0').and_then(|w| w.parse::<usize>().ok()) {
        if value.chars().all(|c| c.is_ascii_digit()) {
            return format!("{value:0>width$}");
        }
    }
    value.to_string()
}

/// Remplace les caractères interdits ou non portables dans une valeur.
fn sanitize_value(v: &str) -> String {
    v.chars()
        .map(|c| match c {
            '/' | '\\' | ':' => '-',
            '<' | '>' | '"' | '|' | '?' | '*' => '_',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

/// Nettoie un composant : parenthèses/crochets vides, espaces multiples,
/// séparateurs orphelins aux extrémités, `.`/`..`, points initiaux.
fn clean_component(c: &str) -> String {
    let mut s = c.to_string();
    loop {
        let before = s.len();
        for empty in ["()", "[]", "( )", "[ ]"] {
            s = s.replace(empty, "");
        }
        if s.len() == before {
            break;
        }
    }
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches(|ch: char| ch == ' ' || ch == '-' || ch == '_' || ch == ',');
    let s = s.trim_start_matches('.');
    match s {
        "" | "." | ".." => String::new(),
        s => s.to_string(),
    }
}

/// Noms de périphériques réservés par Windows, avec ou sans extension.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Rend un composant créable sous Windows : sans point ni espace final, et
/// suffixé `_` s'il s'agit d'un nom réservé. Appliquée après troncature.
fn windows_safe(s: &str) -> String {
    let s = s.trim_end_matches(['.', ' ']);
    if s.is_empty() {
        return "_".into();
    }
    let (stem, ext) = s.find('.').map_or((s, ""), |i| (&s[..i], &s[i..]));
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        format!("{stem}_{ext}")
    } else {
        s.to_string()
    }
}

/// Tronque à `max` octets sans couper un caractère UTF-8.
fn truncate_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> Vars {
        let mut v = Vars::new();
        for (k, val) in pairs {
            v.set(k, val);
        }
        v
    }

    #[test]
    fn movie_with_and_without_year() {
        let t = "{title} ({year})/{title} ({year})";
        let with = render(
            t,
            &vars(&[("title", "Alien"), ("year", "1979")]),
            Some("mkv"),
        );
        assert_eq!(with, PathBuf::from("Alien (1979)/Alien (1979).mkv"));
        let without = render(t, &vars(&[("title", "Alien")]), Some("mkv"));
        assert_eq!(without, PathBuf::from("Alien/Alien.mkv"));
    }

    #[test]
    fn track_padding_and_missing_title() {
        let t = "{artist}/{album}/{track:02} - {title}";
        let p = render(
            t,
            &vars(&[
                ("artist", "AC/DC"),
                ("album", "Back in Black"),
                ("track", "3"),
                ("title", "Hells Bells"),
            ]),
            Some("flac"),
        );
        assert_eq!(
            p,
            PathBuf::from("AC-DC/Back in Black/03 - Hells Bells.flac")
        );
        let p = render(
            t,
            &vars(&[("artist", "X"), ("album", "Y"), ("track", "12")]),
            None,
        );
        assert_eq!(p, PathBuf::from("X/Y/12"));
    }

    #[test]
    fn forbidden_chars_and_dots() {
        let p = render("{title}", &vars(&[("title", "..")]), None);
        assert_eq!(p, PathBuf::from("Sans titre"));
        let p = render("{title}", &vars(&[("title", "Quoi? <Non>*")]), None);
        assert_eq!(p, PathBuf::from("Quoi_ _Non"));
        let p = render("{title}", &vars(&[("title", ".cache")]), None);
        assert_eq!(p, PathBuf::from("cache"));
    }

    #[test]
    fn unicode_truncation_is_safe() {
        let long = "é".repeat(200); // 400 octets
        let p = render("{title}", &vars(&[("title", &long)]), Some("mkv"));
        let name = p.file_name().unwrap().to_str().unwrap();
        assert!(name.len() <= MAX_COMPONENT);
        assert!(name.ends_with(".mkv"));
    }

    #[test]
    fn windows_safe_reserved_and_trailing() {
        assert_eq!(windows_safe("CON"), "CON_");
        assert_eq!(windows_safe("aux.mkv"), "aux_.mkv");
        assert_eq!(windows_safe("Lpt1"), "Lpt1_");
        assert_eq!(windows_safe("COM10"), "COM10");
        assert_eq!(windows_safe("R.E.M."), "R.E.M");
        assert_eq!(windows_safe("Titre. "), "Titre");
        assert_eq!(windows_safe("Console"), "Console");
        assert_eq!(windows_safe("..."), "_");
    }

    #[test]
    fn unknown_variable_and_unclosed_brace() {
        assert_eq!(
            render("{nope} film", &Vars::new(), None),
            PathBuf::from("film")
        );
        assert_eq!(render("a {b", &Vars::new(), None), PathBuf::from("a {b"));
    }
}
