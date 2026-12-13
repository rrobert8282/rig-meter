use rig_meter::startup::Startup;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, RegDeleteTreeW, RegSetKeyValueW,
};

struct TestKey {
    root: String,
}

impl Drop for TestKey {
    fn drop(&mut self) {
        // Delete the entire test root key tree to ensure cleanup even if assertions fail.
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.root).as_ptr());
        }
    }
}

fn make_test_keys(test_name: &str) -> (String, String, TestKey) {
    let root = format!(r"Software\rig-meter-test-{}", test_name);
    let run_key = format!(r"{}\Run", root);
    let approved_key = format!(r"{}\Approved", root);
    let key = TestKey { root };
    (run_key, approved_key, key)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// What Windows writes when the entry is switched in Task Manager: 3 is off, 2 is on.
fn switch_in_task_manager(approved_key: &str, flag: u8) {
    let data = [flag, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(approved_key).as_ptr(),
            wide("rig-meter").as_ptr(),
            REG_BINARY,
            data.as_ptr().cast(),
            data.len() as u32,
        )
    };
    assert_eq!(status, 0);
}

#[test]
fn test_no_keys_returns_false() {
    let (run_key, approved_key, _key) = make_test_keys("no_keys");
    let command = r#""C:\My Apps\rig-meter.exe""#;
    let startup = Startup::new(&run_key, &approved_key, command);

    assert!(!startup.is_enabled());
}

#[test]
fn test_enable_twice() {
    let (run_key, approved_key, _key) = make_test_keys("enable_twice");
    let command = r#""C:\My Apps\rig-meter.exe""#;
    let startup = Startup::new(&run_key, &approved_key, command);

    assert!(startup.set_enabled(true).is_ok());
    assert!(startup.is_enabled());

    assert!(startup.set_enabled(true).is_ok());
    assert!(startup.is_enabled());
}

#[test]
fn test_enable_then_disable() {
    let (run_key, approved_key, _key) = make_test_keys("enable_then_disable");
    let command = r#""C:\My Apps\rig-meter.exe""#;
    let startup = Startup::new(&run_key, &approved_key, command);

    assert!(startup.set_enabled(true).is_ok());
    assert!(startup.is_enabled());

    assert!(startup.set_enabled(false).is_ok());
    assert!(!startup.is_enabled());

    // Deleting a non-existent entry should still be Ok.
    assert!(startup.set_enabled(false).is_ok());
}

#[test]
fn test_different_command_path() {
    let (run_key, approved_key, _key) = make_test_keys("different_command_path");

    // First startup with old command
    let old_command = r#""C:\Old\rig-meter.exe""#;
    let startup_old = Startup::new(&run_key, &approved_key, old_command);
    assert!(startup_old.set_enabled(true).is_ok());
    assert!(startup_old.is_enabled());

    // Second startup with new command
    let new_command = r#""C:\My Apps\rig-meter.exe""#;
    let startup_new = Startup::new(&run_key, &approved_key, new_command);

    // The new one should be false because the Run key contains the old command
    assert!(!startup_new.is_enabled());

    // Enable the new one
    assert!(startup_new.set_enabled(true).is_ok());
    assert!(startup_new.is_enabled());

    // The old one should now be false because the Run key was overwritten
    assert!(!startup_old.is_enabled());
}

#[test]
fn test_switched_off_in_task_manager() {
    let (run_key, approved_key, _key) = make_test_keys("switched_off_in_task_manager");
    let command = r#""C:\My Apps\rig-meter.exe""#;
    let startup = Startup::new(&run_key, &approved_key, command);

    // Enable it
    assert!(startup.set_enabled(true).is_ok());

    switch_in_task_manager(&approved_key, 3);

    // It should now be detected as disabled
    assert!(!startup.is_enabled());

    // Re-enabling should fix it
    assert!(startup.set_enabled(true).is_ok());
    assert!(startup.is_enabled());
}

#[test]
fn test_switched_on_in_task_manager() {
    let (run_key, approved_key, _key) = make_test_keys("switched_on_in_task_manager");
    let command = r#""C:\My Apps\rig-meter.exe""#;
    let startup = Startup::new(&run_key, &approved_key, command);

    // Enable it
    assert!(startup.set_enabled(true).is_ok());

    switch_in_task_manager(&approved_key, 2);

    // It should still be enabled because the Run key has the correct command and the approved flag is even (2)
    assert!(startup.is_enabled());
}
