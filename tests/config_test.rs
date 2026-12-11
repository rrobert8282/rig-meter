use rig_meter::config::{self, Alerts, Config};
use std::fs;
use std::path::Path;

#[test]
fn test_load_or_create_missing_nested_path() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir
        .path()
        .join("dir")
        .join("a")
        .join("b")
        .join("config.toml");
    let result = config::load_or_create(&config_path).unwrap();
    assert_eq!(result, Config::default());
    assert!(config_path.exists());
    let content = fs::read_to_string(&config_path).unwrap();
    let parsed: Config = toml::from_str(&content).unwrap();
    assert_eq!(parsed, Config::default());
}

#[test]
fn test_load_or_create_twice() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().join("config.toml");
    let result1 = config::load_or_create(&config_path).unwrap();
    assert_eq!(result1, Config::default());

    let content_before = fs::read_to_string(&config_path).unwrap();

    let result2 = config::load_or_create(&config_path).unwrap();
    assert_eq!(result2, Config::default());

    let content_after = fs::read_to_string(&config_path).unwrap();
    assert_eq!(content_before, content_after);
}

#[test]
fn test_empty_file() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(&config_path, "").unwrap();
    let result = config::load_or_create(&config_path).unwrap();
    assert_eq!(result, Config::default());
}

#[test]
fn test_power_section() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(&config_path, "[power]\nbaseline_watts = 55.0\n").unwrap();
    let result = config::load_or_create(&config_path).unwrap();
    assert_eq!(result.power.baseline_watts, 55.0);
    assert_eq!(result.power.currency, "USD");
    assert_eq!(result.network.speedtest_minutes, 120);
    assert_eq!(result.alerts, Alerts::default());
}

#[test]
fn test_network_section() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(&config_path, "[network]\nspeedtest_minutes = 0\n").unwrap();
    let content_before = fs::read_to_string(&config_path).unwrap();
    let result = config::load_or_create(&config_path).unwrap();
    assert_eq!(result.network.speedtest_minutes, 0);
    assert_eq!(result.network.ping_targets, vec!["gateway", "1.1.1.1"]);
    let content_after = fs::read_to_string(&config_path).unwrap();
    assert_eq!(content_before, content_after);
}

#[test]
fn test_unknown_section_and_key() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(&config_path, "[future]\nx = 1\n[power]\nextra = true\n").unwrap();
    let result = config::load_or_create(&config_path).unwrap();
    assert_eq!(result, Config::default());
}

#[test]
fn test_invalid_toml() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(&config_path, "[power").unwrap();
    let result = config::load_or_create(&config_path);
    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .contains(&config_path.display().to_string())
    );
}

#[test]
fn test_wrong_type() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(&config_path, "[power]\nbaseline_watts = \"a lot\"\n").unwrap();
    let result = config::load_or_create(&config_path);
    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .contains(&config_path.display().to_string())
    );
}

#[test]
fn test_existing_directory() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().to_path_buf();
    let result = config::load_or_create(&config_path);
    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .contains(&config_path.display().to_string())
    );
}

#[test]
fn test_default_path() {
    let path = config::default_path();
    assert!(path.is_some());
    let path = path.unwrap();
    assert!(path.ends_with(Path::new("rig-meter").join("config.toml")));
}

#[test]
fn test_ui_section() {
    let temp_dir = tempfile::tempdir().unwrap();
    let config_path = temp_dir.path().join("config.toml");
    // A config from before the look switch starts with the default look.
    fs::write(&config_path, "[power]\nbaseline_watts = 55.0\n").unwrap();
    let mut config = config::load_or_create(&config_path).unwrap();
    assert!(!config.ui.terminal && !config.ui.scanlines);

    // Saving the look keeps the rest of the file's settings.
    config.ui.terminal = true;
    config::save(&config_path, &config).unwrap();
    let saved = config::load_or_create(&config_path).unwrap();
    assert!(saved.ui.terminal && !saved.ui.scanlines);
    assert_eq!(saved.power.baseline_watts, 55.0);
}
