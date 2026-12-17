//! One requested output file, written as `path?option=value&...` like the snake action:
//! `dist/dark.svg?palette=github-dark&color_tank=#6ea8fe&color_walls=#0d1117,#0b2540,#103a63,#1a5a8c,#2f6feb`

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Palette {
    Github,
    GithubDark,
    GithubLight,
}

#[derive(Debug, PartialEq)]
pub struct Output {
    pub path: String,
    pub palette: Palette,
    pub color_tank: Option<String>,
    /// Exactly 5 colors like the snake palettes. The first one (open floor) is ignored because
    /// the floor is transparent, then come the walls from level 1 to 4.
    pub color_walls: Option<Vec<String>>,
}

impl Output {
    pub fn parse(spec: &str) -> Result<Output, String> {
        let (path, query) = spec.split_once('?').unwrap_or((spec, ""));
        if path.is_empty() {
            return Err(format!("output `{spec}` has no file path"));
        }
        let mut out = Output {
            path: path.to_string(),
            palette: Palette::Github,
            color_tank: None,
            color_walls: None,
        };
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (key, value) = pair
                .split_once('=')
                .ok_or_else(|| format!("option `{pair}` has no value"))?;
            match key {
                "palette" => {
                    out.palette = match value {
                        "github" => Palette::Github,
                        "github-dark" => Palette::GithubDark,
                        "github-light" => Palette::GithubLight,
                        _ => return Err(format!("unknown palette `{value}`")),
                    }
                }
                "color_tank" => out.color_tank = Some(color(value)?),
                "color_walls" => {
                    let colors = value.split(',').map(color).collect::<Result<Vec<_>, _>>()?;
                    if colors.len() != 5 {
                        return Err(format!("color_walls needs 5 colors, got {}", colors.len()));
                    }
                    out.color_walls = Some(colors);
                }
                _ => return Err(format!("unknown option `{key}`")),
            }
        }
        Ok(out)
    }
}

// Only hex colors: the value ends up inside the SVG, so nothing else gets through.
fn color(value: &str) -> Result<String, String> {
    match value.strip_prefix('#') {
        Some(hex) if matches!(hex.len(), 3 | 6) && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Ok(value.to_string())
        }
        _ => Err(format!("`{value}` is not a hex color like #2f6feb")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_path_uses_defaults() {
        let out = Output::parse("dist/a.svg").unwrap();
        assert_eq!(out.path, "dist/a.svg");
        assert_eq!(out.palette, Palette::Github);
        assert_eq!(out.color_tank, None);
        assert_eq!(out.color_walls, None);
    }

    #[test]
    fn parses_all_options() {
        let out = Output::parse(
            "a.svg?palette=github-dark&color_tank=#6ea8fe&color_walls=#0d1117,#0b2540,#103a63,#1a5a8c,#2f6feb",
        )
        .unwrap();
        assert_eq!(out.palette, Palette::GithubDark);
        assert_eq!(out.color_tank.as_deref(), Some("#6ea8fe"));
        assert_eq!(out.color_walls.unwrap().len(), 5);
    }

    #[test]
    fn rejects_bad_specs() {
        for bad in [
            "",
            "?palette=github",
            "a.svg?palette=neon",
            "a.svg?color_tank=red",
            "a.svg?color_tank=#12",
            r#"a.svg?color_tank=#fff"onload="x"#,
            "a.svg?color_walls=#fff,#fff",
            "a.svg?size=3",
            "a.svg?palette",
        ] {
            assert!(Output::parse(bad).is_err(), "{bad} should be rejected");
        }
    }
}
