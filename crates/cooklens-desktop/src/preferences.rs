use winreg::{enums::HKEY_CURRENT_USER, RegKey};

const JAVA_PREFERENCES_NODE: &str = r"Software\JavaSoft\Prefs\com\planet\cooklens\desktop";
const CAPTURE_ORB_ENABLED_KEY: &str = "captureOrbEnabled";
const MAIN_WINDOW_ALWAYS_ON_TOP_KEY: &str = "mainWindowAlwaysOnTop";
const IGNORED_UPDATE_VERSION_KEY: &str = "ignoredUpdateVersion";

pub struct DesktopPreferences {
    node: Option<RegKey>,
}

impl DesktopPreferences {
    pub fn new() -> Self {
        let current_user = RegKey::predef(HKEY_CURRENT_USER);
        let node = current_user
            .create_subkey(JAVA_PREFERENCES_NODE)
            .map(|(key, _)| key)
            .map_err(|error| eprintln!("[CookLens] 无法打开 Java Preferences：{error}"))
            .ok();
        Self { node }
    }

    pub fn capture_orb_enabled(&self) -> bool {
        self.read_bool(CAPTURE_ORB_ENABLED_KEY, true)
    }

    pub fn set_capture_orb_enabled(&self, enabled: bool) {
        self.write_bool(CAPTURE_ORB_ENABLED_KEY, enabled);
    }

    pub fn main_window_always_on_top(&self) -> bool {
        self.read_bool(MAIN_WINDOW_ALWAYS_ON_TOP_KEY, false)
    }

    pub fn set_main_window_always_on_top(&self, enabled: bool) {
        self.write_bool(MAIN_WINDOW_ALWAYS_ON_TOP_KEY, enabled);
    }

    pub fn ignored_update_version(&self) -> Option<String> {
        self.node
            .as_ref()
            .and_then(|node| node.get_value::<String, _>(IGNORED_UPDATE_VERSION_KEY).ok())
    }

    pub fn set_ignored_update_version(&self, version: &str) {
        if let Some(node) = &self.node {
            if let Err(error) = node.set_value(IGNORED_UPDATE_VERSION_KEY, &version.to_owned()) {
                eprintln!("[CookLens] 无法保存忽略的更新版本：{error}");
            }
        }
    }

    pub fn is_update_version_ignored(&self, version: &str) -> bool {
        is_ignored_update_version(version, self.ignored_update_version().as_deref())
    }

    fn read_bool(&self, name: &str, default: bool) -> bool {
        self.node
            .as_ref()
            .and_then(|node| node.get_value::<String, _>(name).ok())
            .and_then(|value| match value.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            })
            .unwrap_or(default)
    }

    fn write_bool(&self, name: &str, value: bool) {
        if let Some(node) = &self.node {
            if let Err(error) = node.set_value(name, &value.to_string()) {
                eprintln!("[CookLens] 无法保存偏好 {name}：{error}");
            }
        }
    }
}

impl Default for DesktopPreferences {
    fn default() -> Self {
        Self::new()
    }
}

fn is_ignored_update_version(version: &str, ignored_version: Option<&str>) -> bool {
    ignored_version == Some(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_ignored_version_is_filtered() {
        assert!(is_ignored_update_version("0.2.0", Some("0.2.0")));
        assert!(!is_ignored_update_version("0.3.0", Some("0.2.0")));
        assert!(!is_ignored_update_version("0.2.0", None));
    }
}
