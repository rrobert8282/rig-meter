use rig_core::collectors::agents::locate;
use rig_core::config::Agents;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

fn setup_claude_home(temp: &tempfile::TempDir, name: &str) -> PathBuf {
    let home = temp.path().join(name);
    fs::create_dir_all(home.join(r".claude\projects")).unwrap();
    home
}

fn setup_opencode_home(temp: &tempfile::TempDir, name: &str) -> PathBuf {
    let home = temp.path().join(name);
    let db_path = home.join(r".local\share\opencode\opencode.db");
    fs::create_dir_all(db_path.parent().unwrap()).unwrap();
    fs::write(&db_path, "").unwrap();
    home
}

#[test]
fn test_fill_in_second_home_has_claude_projects() {
    let temp = tempdir().unwrap();
    let home1 = temp.path().join("home1");
    fs::create_dir_all(&home1).unwrap();
    let home2 = setup_claude_home(&temp, "home2");

    let mut agents = Agents::default();
    locate::fill_in(&mut agents, &[home1.clone(), home2.clone()]);

    assert_eq!(agents.claude_projects, home2.join(r".claude\projects"));
    assert!(agents.opencode_db.as_os_str().is_empty());
}

#[test]
fn test_fill_in_both_homes_have_claude_projects() {
    let temp = tempdir().unwrap();
    let home1 = setup_claude_home(&temp, "home1");
    let home2 = setup_claude_home(&temp, "home2");

    let mut agents = Agents::default();
    locate::fill_in(&mut agents, &[home1.clone(), home2.clone()]);

    assert_eq!(agents.claude_projects, home1.join(r".claude\projects"));
    assert!(agents.opencode_db.as_os_str().is_empty());
}

#[test]
fn test_fill_in_home_has_opencode_db() {
    let temp = tempdir().unwrap();
    let home = setup_opencode_home(&temp, "home");

    let mut agents = Agents::default();
    locate::fill_in(&mut agents, std::slice::from_ref(&home));

    assert!(agents.claude_projects.as_os_str().is_empty());
    assert_eq!(
        agents.opencode_db,
        home.join(r".local\share\opencode\opencode.db")
    );
}

#[test]
fn test_fill_in_claude_projects_already_set() {
    let temp = tempdir().unwrap();
    let home = setup_claude_home(&temp, "home");
    let existing_path = PathBuf::from(r"D:\logs");

    let mut agents = Agents {
        claude_projects: existing_path.clone(),
        ..Default::default()
    };
    locate::fill_in(&mut agents, &[home]);

    assert_eq!(agents.claude_projects, existing_path);
    assert!(agents.opencode_db.as_os_str().is_empty());
}

#[test]
fn test_fill_in_empty_homes_list() {
    let mut agents = Agents::default();
    locate::fill_in(&mut agents, &[]);

    assert_eq!(agents, Agents::default());
}

#[test]
fn test_fill_in_folder_created_between_calls() {
    let temp = tempdir().unwrap();
    let home = temp.path().join("home");
    fs::create_dir_all(&home).unwrap();

    let mut agents = Agents::default();
    locate::fill_in(&mut agents, std::slice::from_ref(&home));
    assert!(agents.claude_projects.as_os_str().is_empty());

    fs::create_dir_all(home.join(r".claude\projects")).unwrap();
    locate::fill_in(&mut agents, std::slice::from_ref(&home));

    assert_eq!(agents.claude_projects, home.join(r".claude\projects"));
}

#[test]
fn test_incomplete_default() {
    let agents = Agents::default();
    assert!(locate::incomplete(&agents));
}

#[test]
fn test_incomplete_partial_and_complete() {
    let mut agents = Agents {
        claude_projects: PathBuf::from(r"C:\some\path"),
        ..Default::default()
    };
    assert!(locate::incomplete(&agents));

    agents.opencode_db = PathBuf::from(r"D:\db");
    assert!(!locate::incomplete(&agents));
}
