use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use toml::Value;

pub const PROTOCOL_VERSION: i64 = 1;
pub const MAX_CONFIG_BYTES: u64 = 64 * 1024;
pub const MAX_RESOURCE_BYTES: u64 = 64 * 1024 * 1024;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl ConfigError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Defaults {
    pub install_location: String,
    pub create_start_menu_folder: bool,
    pub create_desktop_shortcut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Background {
    Color(String),
    Effect(String),
    Image(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientConfig {
    pub name: String,
    pub app_id: Option<String>,
    pub version: Option<String>,
    pub version_code: Option<i64>,
    pub icon_path: Option<PathBuf>,
    pub background: Background,
    pub defaults: Defaults,
}

pub fn read_config(package_root: &Path) -> Result<ClientConfig, ConfigError> {
    let package_root = fs::canonicalize(package_root)
        .map_err(|error| ConfigError::new(format!("cannot resolve package root: {error}")))?;
    if !package_root.is_dir() {
        return Err(ConfigError::new("package root is not a directory"));
    }

    let config_path = package_root.join("config.toml");
    require_plain_file(&config_path, "config.toml", MAX_CONFIG_BYTES)?;
    let raw = fs::read(&config_path)
        .map_err(|error| ConfigError::new(format!("cannot read config.toml: {error}")))?;
    if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(ConfigError::new("config.toml must not start with a BOM"));
    }
    let text = std::str::from_utf8(&raw)
        .map_err(|_| ConfigError::new("config.toml is not valid UTF-8 TOML"))?;
    let document: Value = toml::from_str(text)
        .map_err(|_| ConfigError::new("config.toml is not valid UTF-8 TOML"))?;
    let document = document
        .as_table()
        .ok_or_else(|| ConfigError::new("config.toml root must be a table"))?;

    if document.get("protocol").and_then(Value::as_integer) != Some(PROTOCOL_VERSION) {
        return Err(ConfigError::new("unsupported AIP protocol"));
    }

    let name = document
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| ConfigError::new("name must be a string of 1 to 128 characters"))?;
    let name_length = name.chars().count();
    if !(1..=128).contains(&name_length) || name.chars().any(|character| character.is_control()) {
        return Err(ConfigError::new(
            "name must be a string of 1 to 128 characters without control characters",
        ));
    }

    let app_id = optional_text(document.get("appId"), "appId")?;
    if let Some(app_id) = &app_id {
        validate_app_id(app_id)?;
    }
    let version = optional_text(document.get("version"), "version")?;
    if let Some(version) = &version {
        validate_version(version)?;
    }
    let version_code = match document.get("versionCode") {
        Some(Value::Integer(value)) if *value >= 0 => Some(*value),
        Some(Value::Integer(_)) => {
            return Err(ConfigError::new("versionCode must not be negative"));
        }
        Some(_) => return Err(ConfigError::new("versionCode must be an integer")),
        None => None,
    };

    let defaults = document
        .get("defaults")
        .and_then(Value::as_table)
        .ok_or_else(|| ConfigError::new("defaults must be a table"))?;
    let install_location = defaults
        .get("installLocation")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ConfigError::new("defaults.installLocation must be a non-empty string"))?;
    let create_start_menu_folder = defaults
        .get("createStartMenuFolder")
        .and_then(Value::as_bool)
        .ok_or_else(|| ConfigError::new("shortcut defaults must be booleans"))?;
    let create_desktop_shortcut = defaults
        .get("createDesktopShortcut")
        .and_then(Value::as_bool)
        .ok_or_else(|| ConfigError::new("shortcut defaults must be booleans"))?;

    Ok(ClientConfig {
        name: name.to_owned(),
        app_id,
        version,
        version_code,
        icon_path: resolve_image(&package_root, document.get("icon"), "icon")
            .ok()
            .flatten(),
        background: resolve_background(&package_root, document.get("background"))?,
        defaults: Defaults {
            install_location: expand_environment(install_location)?,
            create_start_menu_folder,
            create_desktop_shortcut,
        },
    })
}

fn optional_text(value: Option<&Value>, field: &str) -> Result<Option<String>, ConfigError> {
    match value {
        Some(Value::String(value)) if value.is_empty() => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(ConfigError::new(format!("{field} must be a string"))),
        None => Ok(None),
    }
}

fn validate_app_id(value: &str) -> Result<(), ConfigError> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    {
        return Err(ConfigError::new(
            "appId must be 1-128 ASCII letters, digits, dots, dashes or underscores",
        ));
    }
    Ok(())
}

fn validate_version(value: &str) -> Result<(), ConfigError> {
    if value.is_empty() || value.chars().count() > 64 || value.chars().any(char::is_control) {
        return Err(ConfigError::new(
            "version must be 1-64 characters without control characters",
        ));
    }
    Ok(())
}

pub fn expand_environment(value: &str) -> Result<String, ConfigError> {
    expand_environment_with(value, |name| std::env::var(name).ok())
}

fn expand_environment_with(
    value: &str,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<String, ConfigError> {
    let mut output = String::with_capacity(value.len());
    let mut cursor = 0;
    while cursor < value.len() {
        let Some(relative_start) = value[cursor..].find('%') else {
            output.push_str(&value[cursor..]);
            break;
        };
        let start = cursor + relative_start;
        output.push_str(&value[cursor..start]);
        let Some(relative_end) = value[start + 1..].find('%') else {
            output.push_str(&value[start..]);
            break;
        };
        let end = start + 1 + relative_end;
        let name = &value[start + 1..end];
        if name.is_empty() {
            output.push_str("%%");
        } else {
            let expanded = lookup(name).ok_or_else(|| {
                ConfigError::new(format!("environment variable %{name}% is not defined"))
            })?;
            output.push_str(&expanded);
        }
        cursor = end + 1;
    }
    Ok(output)
}

fn resolve_background(
    package_root: &Path,
    value: Option<&Value>,
) -> Result<Background, ConfigError> {
    let Some(value) = value else {
        return Ok(Background::Color("#FFFFFF".to_owned()));
    };
    let Some(value) = value.as_str() else {
        return Err(ConfigError::new("background must be a string"));
    };
    if value.is_empty() {
        return Ok(Background::Color("#FFFFFF".to_owned()));
    }
    let lowered = value.to_ascii_lowercase();
    let effect = match lowered.as_str() {
        "acrylic" | "acrylicblur" => Some("acrylic"),
        "mica" | "windowsmanaged" => Some("mica"),
        "transparent" => Some("none"),
        _ => None,
    };
    if let Some(effect) = effect {
        return Ok(Background::Effect(effect.to_owned()));
    }
    if is_hex_color(value) {
        return Ok(Background::Color(value.to_owned()));
    }
    Ok(resolve_image(
        package_root,
        Some(&Value::String(value.to_owned())),
        "background",
    )
    .ok()
    .flatten()
    .map_or_else(
        || Background::Color("#FFFFFF".to_owned()),
        Background::Image,
    ))
}

fn resolve_image(
    package_root: &Path,
    value: Option<&Value>,
    field: &str,
) -> Result<Option<PathBuf>, ConfigError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Some(value) = value.as_str() else {
        return Err(ConfigError::new(format!("{field} must be a string")));
    };
    if value.is_empty() {
        return Ok(None);
    }
    let relative = validate_relative_path(value)?;
    let candidate = relative
        .split('/')
        .fold(package_root.to_path_buf(), |path, component| {
            path.join(component)
        });
    require_plain_file(&candidate, field, MAX_RESOURCE_BYTES)?;
    let candidate = fs::canonicalize(&candidate)
        .map_err(|error| ConfigError::new(format!("cannot resolve {field}: {error}")))?;
    if !candidate.starts_with(package_root) {
        return Err(ConfigError::new(format!(
            "{field} escapes the package root"
        )));
    }
    Ok(Some(candidate))
}

fn validate_relative_path(value: &str) -> Result<String, ConfigError> {
    let normalized = value.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return Err(ConfigError::new("resource path must be package-relative"));
    }
    let components: Vec<_> = normalized.split('/').collect();
    if components.is_empty() || components.iter().any(|component| component.is_empty()) {
        return Err(ConfigError::new(
            "resource path contains an empty component",
        ));
    }
    for component in components {
        if matches!(component, "." | "..") {
            return Err(ConfigError::new(
                "resource path contains a relative component",
            ));
        }
        if component.ends_with('.') || component.ends_with(' ') {
            return Err(ConfigError::new(
                "resource component ends with a dot or space",
            ));
        }
        if component.chars().any(|character| {
            matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*') || character.is_control()
        }) {
            return Err(ConfigError::new(format!(
                "invalid resource component: {component:?}"
            )));
        }
        if is_device_name(component) {
            return Err(ConfigError::new(format!(
                "invalid resource component: {component:?}"
            )));
        }
    }
    Ok(normalized)
}

fn is_device_name(component: &str) -> bool {
    let stem = component
        .split_once('.')
        .map_or(component, |(stem, _)| stem)
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .and_then(|suffix| suffix.parse::<u8>().ok())
        .is_some_and(|number| (1..=9).contains(&number))
        || stem
            .strip_prefix("LPT")
            .and_then(|suffix| suffix.parse::<u8>().ok())
            .is_some_and(|number| (1..=9).contains(&number))
}

fn require_plain_file(path: &Path, label: &str, max_size: u64) -> Result<(), ConfigError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| ConfigError::new(format!("cannot inspect {label}: {error}")))?;
    if is_reparse_point(&metadata) {
        return Err(ConfigError::new(format!(
            "{label} must not be a reparse point"
        )));
    }
    if !metadata.is_file() {
        return Err(ConfigError::new(format!("{label} is not a regular file")));
    }
    if metadata.len() > max_size {
        return Err(ConfigError::new(format!("{label} is too large")));
    }
    for ancestor in path.ancestors().skip(1) {
        let Ok(metadata) = fs::symlink_metadata(ancestor) else {
            continue;
        };
        if is_reparse_point(&metadata) {
            return Err(ConfigError::new(format!(
                "{label} has a reparse-point ancestor"
            )));
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(target_os = "windows"))]
fn is_reparse_point(_: &fs::Metadata) -> bool {
    false
}

fn is_hex_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn color_is_dark(value: &str) -> bool {
    if !is_hex_color(value) {
        return false;
    }
    let channel = |range: std::ops::Range<usize>| {
        u8::from_str_radix(&value[range], 16).unwrap_or(255) as f32 / 255.0
    };
    let luminance = 0.2126 * channel(1..3) + 0.7152 * channel(3..5) + 0.0722 * channel(5..7);
    luminance < 0.5
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("voidclient-config-{}-{nonce}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_config(root: &Path, text: &str) {
        fs::write(root.join("config.toml"), text).unwrap();
    }

    #[test]
    fn reads_config_and_resolves_resources() {
        let dir = TestDir::new();
        fs::create_dir_all(dir.path().join("assets")).unwrap();
        fs::write(dir.path().join("assets/icon.ico"), b"icon").unwrap();
        fs::write(dir.path().join("assets/background.png"), b"image").unwrap();
        write_config(
            dir.path(),
            r#"protocol = 1
name = "Example App"
appId = "com.example.app"
version = "1.2.3"
versionCode = 10203
icon = "assets/icon.ico"
background = "assets/background.png"

[defaults]
installLocation = 'C:\Apps\Example'
createStartMenuFolder = true
createDesktopShortcut = false
"#,
        );
        let config = read_config(dir.path()).unwrap();
        assert_eq!(config.name, "Example App");
        assert_eq!(config.app_id.as_deref(), Some("com.example.app"));
        assert_eq!(config.version.as_deref(), Some("1.2.3"));
        assert_eq!(config.version_code, Some(10203));
        assert!(config.icon_path.is_some());
        assert!(matches!(config.background, Background::Image(_)));
        assert_eq!(config.defaults.install_location, r"C:\Apps\Example");
        assert!(config.defaults.create_start_menu_folder);
        assert!(!config.defaults.create_desktop_shortcut);
    }

    #[test]
    fn color_effect_and_invalid_resources_fall_back() {
        let dir = TestDir::new();
        write_config(
            dir.path(),
            r#"protocol = 1
name = "Example"
icon = "../outside.ico"
background = "acrylic"

[defaults]
installLocation = 'C:\Apps\Example'
createStartMenuFolder = true
createDesktopShortcut = true
"#,
        );
        let config = read_config(dir.path()).unwrap();
        assert_eq!(config.icon_path, None);
        assert_eq!(config.background, Background::Effect("acrylic".to_owned()));
    }

    #[test]
    fn rejects_invalid_protocol_and_shortcuts() {
        let dir = TestDir::new();
        write_config(
            dir.path(),
            r#"protocol = true
name = "Example"

[defaults]
installLocation = 'C:\Apps\Example'
createStartMenuFolder = true
createDesktopShortcut = true
"#,
        );
        assert!(read_config(dir.path()).is_err());

        write_config(
            dir.path(),
            r#"protocol = 1
name = "Example"

[defaults]
installLocation = 'C:\Apps\Example'
createStartMenuFolder = "yes"
createDesktopShortcut = true
"#,
        );
        assert!(read_config(dir.path()).is_err());

        write_config(
            dir.path(),
            r#"protocol = 1
name = "Example"
appId = "invalid/id"
versionCode = -1

[defaults]
installLocation = 'C:\Apps\Example'
createStartMenuFolder = true
createDesktopShortcut = true
"#,
        );
        assert!(read_config(dir.path()).is_err());
    }

    #[test]
    fn environment_expansion_is_strict() {
        let expanded = expand_environment_with(r"%LocalAppData%\Programs\App", |name| {
            (name == "LocalAppData").then(|| r"C:\Users\Test\AppData\Local".to_owned())
        })
        .unwrap();
        assert_eq!(expanded, r"C:\Users\Test\AppData\Local\Programs\App");
        assert!(expand_environment_with("%MISSING%", |_| None).is_err());
        assert_eq!(
            expand_environment_with("100%% done", |_| None).unwrap(),
            "100%% done"
        );
    }

    #[test]
    fn rejects_unsafe_resource_paths() {
        assert!(validate_relative_path("../outside.ico").is_err());
        assert!(validate_relative_path(r"C:\outside.ico").is_err());
        assert!(validate_relative_path("assets/CON.txt").is_err());
        assert!(validate_relative_path("assets/good.ico").is_ok());
    }

    #[test]
    fn color_luminance_selects_dark_text_theme() {
        assert!(!color_is_dark("#FFFFFF"));
        assert!(color_is_dark("#101820"));
        assert!(!color_is_dark("not-a-color"));
    }
}
