//! File-backed style overrides for editable Markdown.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use winc_theme::markdown::MarkdownTheme;

use crate::app::{App, NoticeKind};

const MAX_BYTES: u64 = 64 * 1024;
const CHECK_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct Cache {
    selected: Option<(PathBuf, String)>,
    next_check: Option<Instant>,
    style: Option<MarkdownTheme>,
    revision: u64,
    warning: Option<String>,
}

impl Cache {
    pub(crate) fn style(&self) -> MarkdownTheme {
        self.style.unwrap_or_default()
    }

    fn refresh(&mut self, config_dir: &Path, name: &str, now: Instant) -> Option<String> {
        let same_selection = self
            .selected
            .as_ref()
            .is_some_and(|(dir, id)| dir == config_dir && id == name);
        if same_selection && self.next_check.is_some_and(|next| now < next) {
            return None;
        }
        self.selected = Some((config_dir.to_owned(), name.to_owned()));
        self.next_check = Some(now + CHECK_INTERVAL);

        let (style, warning) = match load(config_dir, name) {
            Ok(style) => (Some(style), None),
            Err(problem) => (None, Some(problem)),
        };
        if self.style != style {
            self.style = style;
            self.revision = self.revision.wrapping_add(1);
        }
        let changed = !same_selection || self.warning != warning;
        self.warning = warning;
        changed.then(|| self.warning.clone()).flatten()
    }
}

fn load(config_dir: &Path, name: &str) -> Result<MarkdownTheme, String> {
    if name.is_empty()
        || name.len() > 100
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err("markdown.theme must be a theme name, not a path".into());
    }
    let path = config_dir
        .join("markdown-themes")
        .join(format!("{name}.json"));
    let read = || -> Result<MarkdownTheme, String> {
        let meta = path.metadata().map_err(|err| err.to_string())?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err("expected a regular theme file of at most 64 KiB".into());
        }
        let file = std::fs::File::open(&path).map_err(|err| err.to_string())?;
        let mut text = String::new();
        file.take(MAX_BYTES + 1)
            .read_to_string(&mut text)
            .map_err(|err| err.to_string())?;
        if text.len() as u64 > MAX_BYTES {
            return Err("theme file exceeds 64 KiB".into());
        }
        MarkdownTheme::parse(&text)
    };
    read().map_err(|err| format!("Markdown theme {}: {err}", path.display()))
}

impl App {
    /// Resolve the theme only when drawing a dark, editable Markdown view.
    pub(crate) fn markdown_theme(&mut self) -> (Option<u64>, MarkdownTheme) {
        if !self.palette.dark || !self.markdown_live() {
            return (None, MarkdownTheme::default());
        }
        let Some((dir, name)) = self
            .store
            .config_path
            .as_deref()
            .and_then(Path::parent)
            .zip(self.config.markdown_theme.as_deref())
        else {
            // Recheck the file immediately if the user opts in again.
            self.preview.markdown.theme.next_check = None;
            return (None, MarkdownTheme::default());
        };
        let cache = &mut self.preview.markdown.theme;
        let warning = cache.refresh(dir, name, Instant::now());
        let style = (cache.style.map(|_| cache.revision), cache.style());
        if let Some(warning) = warning {
            self.notify(NoticeKind::Warning, warning);
        }
        style
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_render::Color;
    use winc_theme::markdown::Role;

    #[test]
    fn cache_reloads_and_falls_back_without_repeating_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let themes = dir.path().join("markdown-themes");
        std::fs::create_dir(&themes).unwrap();
        let path = themes.join("example.json");
        let mut cache = Cache::default();
        let now = Instant::now();
        std::fs::write(&path, r##"{"colors":{"heading":"#123456"}}"##).unwrap();
        assert!(cache.refresh(dir.path(), "example", now).is_none());
        assert_eq!(
            cache.style().color(Role::Heading),
            Some(Color::hex(0x123456))
        );
        let original = cache.revision;
        std::fs::write(&path, r##"{"colors":{"heading":"#abcdef"}}"##).unwrap();
        assert!(
            cache
                .refresh(dir.path(), "example", now + CHECK_INTERVAL)
                .is_none()
        );
        assert_eq!(
            cache.style().color(Role::Heading),
            Some(Color::hex(0xabcdef))
        );
        assert_ne!(cache.revision, original);
        std::fs::write(&path, "{").unwrap();
        assert!(
            cache
                .refresh(dir.path(), "example", now + CHECK_INTERVAL * 2)
                .is_some()
        );
        assert!(cache.style.is_none());
        assert!(
            cache
                .refresh(dir.path(), "example", now + CHECK_INTERVAL * 3)
                .is_none()
        );
        assert!(cache.refresh(dir.path(), "../example", now).is_some());
    }
}
