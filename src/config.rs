use std::{
    fs,
    path::{Path, PathBuf},
};

const CONFIG_DIR_NAME: &str = ".Plorn";
const LEGACY_CONFIG_DIR_NAME: &str = ".kubernetes-dashboard";
const CONFIG_FILE_NAME: &str = "config.yaml";
const DEFAULT_NAMESPACE: &str = "all";
const INDENT: &str = "    ";

#[derive(Debug, Clone)]
pub struct Config {
    path: Option<PathBuf>,
    current_namespace: String,
    window_width: Option<u32>,
    window_height: Option<u32>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            path: None,
            current_namespace: DEFAULT_NAMESPACE.to_string(),
            window_width: None,
            window_height: None,
        }
    }
}

impl Config {
    /// Loads `~/.Plorn/config.yaml` (using the platform home directory),
    /// migrating a legacy `~/.kubernetes-dashboard/config.yaml` when present and
    /// creating the directory and default file when missing.
    pub fn load_or_create() -> Self {
        match dirs::home_dir() {
            Some(home) => Self::load_or_create_in(&home),
            None => Self::default(),
        }
    }

    fn load_or_create_in(home: &Path) -> Self {
        let path = home.join(CONFIG_DIR_NAME).join(CONFIG_FILE_NAME);
        if !path.exists() {
            let legacy = home.join(LEGACY_CONFIG_DIR_NAME).join(CONFIG_FILE_NAME);
            if let Ok(contents) = fs::read_to_string(legacy) {
                if let Some(parent) = path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(&path, contents);
            }
        }
        Self::load_or_create_at(path)
    }

    fn load_or_create_at(path: PathBuf) -> Self {
        let mut config = Self {
            path: Some(path),
            ..Self::default()
        };

        let existing = config
            .path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok());
        match existing {
            Some(contents) => {
                if let Some(namespace) = parse_current_namespace(&contents) {
                    config.current_namespace = namespace;
                } else {
                    let _ = config.save();
                }
                if let (Some(width), Some(height)) = (
                    parse_window_dimension(&contents, "window_width"),
                    parse_window_dimension(&contents, "window_height"),
                ) {
                    config.window_width = Some(width);
                    config.window_height = Some(height);
                }
            }
            None => {
                let _ = config.save();
            }
        }

        config
    }

    /// Returns `None` for the "all namespaces" view, or the saved namespace.
    pub fn current_filter(&self) -> Option<String> {
        if is_all(&self.current_namespace) {
            None
        } else {
            Some(self.current_namespace.clone())
        }
    }

    /// Last saved window size in logical pixels, when both dimensions exist.
    pub fn window_size(&self) -> Option<(f32, f32)> {
        match (self.window_width, self.window_height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => {
                Some((width as f32, height as f32))
            }
            _ => None,
        }
    }

    pub fn set_namespace(&mut self, namespace: Option<&str>) {
        let namespace = namespace
            .map(str::trim)
            .filter(|namespace| !namespace.is_empty() && !is_all(namespace))
            .unwrap_or(DEFAULT_NAMESPACE);
        let file_missing = self.path.as_ref().is_some_and(|path| !path.exists());
        if self.current_namespace != namespace || file_missing {
            self.current_namespace = namespace.to_string();
            let _ = self.save();
        }
    }

    /// Updates the in-memory window size without writing to disk yet.
    /// Returns whether the stored size actually changed.
    pub fn set_window_size(&mut self, width: f32, height: f32) -> bool {
        let width = width.round().max(1.0) as u32;
        let height = height.round().max(1.0) as u32;
        let changed = self.window_width != Some(width) || self.window_height != Some(height);
        self.window_width = Some(width);
        self.window_height = Some(height);
        changed
    }

    /// Writes the current config (namespace + window size) to disk immediately.
    pub fn save_now(&self) {
        let _ = self.save();
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut contents = format!(
            "{INDENT}current_namespace: {}\n",
            yaml_scalar(&self.current_namespace)
        );
        if let (Some(width), Some(height)) = (self.window_width, self.window_height) {
            contents.push_str(&format!(
                "{INDENT}window_width: {width}\n{INDENT}window_height: {height}\n"
            ));
        }
        fs::write(path, contents)
    }
}

fn is_all(namespace: &str) -> bool {
    namespace.eq_ignore_ascii_case(DEFAULT_NAMESPACE)
}

fn yaml_scalar(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'));
    if plain {
        value.to_string()
    } else {
        format!("{value:?}")
    }
}

fn parse_value(contents: &str, key: &str) -> Option<String> {
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((line_key, value)) = line.split_once(':') else {
            continue;
        };
        if line_key.trim() != key {
            continue;
        }

        let mut value = value.trim();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            value = &value[1..value.len() - 1];
        }
        return Some(value.trim().to_string());
    }
    None
}

fn parse_current_namespace(contents: &str) -> Option<String> {
    let value = parse_value(contents, "current_namespace")?;
    if value.is_empty() || is_all(&value) {
        Some(DEFAULT_NAMESPACE.to_string())
    } else {
        Some(value)
    }
}

fn parse_window_dimension(contents: &str, key: &str) -> Option<u32> {
    let value = parse_value(contents, key)?;
    let parsed: u32 = value.parse().ok()?;
    (parsed > 0).then_some(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_home(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "plorn-config-test-{}-{nanos}-{tag}",
            std::process::id()
        ))
    }

    fn temp_config_path(tag: &str) -> PathBuf {
        temp_home(tag).join(CONFIG_DIR_NAME).join(CONFIG_FILE_NAME)
    }

    fn cleanup(path: &PathBuf) {
        if let Some(dir) = path.parent().and_then(|parent| parent.parent()) {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn creates_config_with_four_space_indentation() {
        let path = temp_config_path("default");
        cleanup(&path);

        let config = Config::load_or_create_at(path.clone());
        assert_eq!(config.current_filter(), None);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "    current_namespace: all\n"
        );

        cleanup(&path);
    }

    #[test]
    fn persists_and_restores_selected_namespace() {
        let path = temp_config_path("persist");
        cleanup(&path);

        let mut config = Config::load_or_create_at(path.clone());
        config.set_namespace(Some("production"));
        assert_eq!(config.current_filter().as_deref(), Some("production"));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "    current_namespace: production\n"
        );

        let reloaded = Config::load_or_create_at(path.clone());
        assert_eq!(reloaded.current_filter().as_deref(), Some("production"));

        let mut reloaded = reloaded;
        reloaded.set_namespace(None);
        assert_eq!(reloaded.current_filter(), None);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "    current_namespace: all\n"
        );

        cleanup(&path);
    }

    #[test]
    fn reads_plain_and_quoted_yaml_values() {
        let path = temp_config_path("parse");
        cleanup(&path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "current_namespace: \"kube-system\"\n").unwrap();

        let config = Config::load_or_create_at(path.clone());
        assert_eq!(config.current_filter().as_deref(), Some("kube-system"));
        assert_eq!(config.window_size(), None);

        fs::write(&path, "# comment\ncurrent_namespace: ''\n").unwrap();
        let config = Config::load_or_create_at(path.clone());
        assert_eq!(config.current_filter(), None);

        cleanup(&path);
    }

    #[test]
    fn persists_and_restores_window_size() {
        let path = temp_config_path("window-size");
        cleanup(&path);

        let mut config = Config::load_or_create_at(path.clone());
        config.set_namespace(Some("production"));
        assert_eq!(config.window_size(), None);

        assert!(config.set_window_size(1180.4, 690.6));
        assert!(!config.set_window_size(1180.0, 691.0));
        assert_eq!(config.window_size(), Some((1180.0, 691.0)));
        // Updating the size is in-memory until explicitly saved.
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "    current_namespace: production\n"
        );

        config.save_now();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "    current_namespace: production\n    window_width: 1180\n    window_height: 691\n"
        );

        let reloaded = Config::load_or_create_at(path.clone());
        assert_eq!(reloaded.current_filter().as_deref(), Some("production"));
        assert_eq!(reloaded.window_size(), Some((1180.0, 691.0)));

        let mut reloaded = reloaded;
        reloaded.set_namespace(None);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "    current_namespace: all\n    window_width: 1180\n    window_height: 691\n"
        );

        cleanup(&path);
    }

    #[test]
    fn ignores_invalid_or_partial_window_dimensions() {
        let path = temp_config_path("invalid-window-size");
        cleanup(&path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        for contents in [
            "    current_namespace: all\n    window_width: nope\n    window_height: 700\n",
            "    current_namespace: all\n    window_width: 0\n    window_height: 700\n",
            "    current_namespace: all\n    window_width: 900\n",
        ] {
            fs::write(&path, contents).unwrap();
            let config = Config::load_or_create_at(path.clone());
            assert_eq!(config.window_size(), None);
            assert_eq!(config.current_filter(), None);
        }

        cleanup(&path);
    }

    #[test]
    fn migrates_legacy_config_directory() {
        let home = temp_home("legacy");
        let _ = fs::remove_dir_all(&home);
        let legacy_path = home.join(LEGACY_CONFIG_DIR_NAME).join(CONFIG_FILE_NAME);
        fs::create_dir_all(legacy_path.parent().unwrap()).unwrap();
        let legacy_contents =
            "    current_namespace: production\n    window_width: 1116\n    window_height: 620\n";
        fs::write(&legacy_path, legacy_contents).unwrap();

        let config = Config::load_or_create_in(&home);
        assert_eq!(config.current_filter().as_deref(), Some("production"));
        assert_eq!(config.window_size(), Some((1116.0, 620.0)));
        let migrated_path = home.join(CONFIG_DIR_NAME).join(CONFIG_FILE_NAME);
        assert_eq!(fs::read_to_string(&migrated_path).unwrap(), legacy_contents);

        let _ = fs::remove_dir_all(&home);
    }
}
