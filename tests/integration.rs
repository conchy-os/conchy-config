use std::fs;
use std::process::Command;
use tempfile::tempdir;

#[test]
fn test_cli_init_and_get_set() {
    let tmp = tempdir().unwrap();
    let tmp_path = tmp.path().to_str().unwrap();
    let bin = env!("CARGO_BIN_EXE_conchy-config");

    // 1. Initialize configs in temp directory
    let init_res = Command::new(bin)
        .args(["-C", tmp_path, "init"])
        .output()
        .expect("Failed to run conchy-config init");
    assert!(init_res.status.success());

    // 2. Read default layout.gaps
    let get_res = Command::new(bin)
        .args(["-C", tmp_path, "get", "wm", "layout.gaps"])
        .output()
        .expect("Failed to run conchy-config get");
    assert!(get_res.status.success());
    let gaps = String::from_utf8_lossy(&get_res.stdout).trim().to_string();
    assert_eq!(gaps, "16");

    // 3. Set layout.gaps to 32
    let set_res = Command::new(bin)
        .args(["-C", tmp_path, "set", "wm", "layout.gaps", "32"])
        .output()
        .expect("Failed to run conchy-config set");
    assert!(set_res.status.success());

    // 4. Verify value is updated
    let get_updated = Command::new(bin)
        .args(["-C", tmp_path, "get", "wm", "layout.gaps"])
        .output()
        .expect("Failed to run conchy-config get updated");
    assert!(get_updated.status.success());
    let updated_gaps = String::from_utf8_lossy(&get_updated.stdout)
        .trim()
        .to_string();
    assert_eq!(updated_gaps, "32");

    // 5. Check list output
    let list_res = Command::new(bin)
        .args(["-C", tmp_path, "list", "wm"])
        .output()
        .expect("Failed to run conchy-config list");
    assert!(list_res.status.success());
    let list_stdout = String::from_utf8_lossy(&list_res.stdout);
    assert!(list_stdout.contains("layout.gaps = 32"));

    // 6. Verify comments are preserved in wm.kdl
    let wm_content = fs::read_to_string(tmp.path().join("wm.kdl")).unwrap();
    assert!(wm_content.contains("// Layout and gaps"));
    assert!(wm_content.contains("gaps 32"));
}

#[test]
fn test_cli_session_config() {
    let tmp = tempdir().unwrap();
    let tmp_path = tmp.path().to_str().unwrap();
    let bin = env!("CARGO_BIN_EXE_conchy-config");

    // Init
    let _ = Command::new(bin)
        .args(["-C", tmp_path, "init"])
        .output()
        .unwrap();

    // Check session timeout
    let get_res = Command::new(bin)
        .args([
            "-C",
            tmp_path,
            "get",
            "session",
            "session.socket-wait-timeout",
        ])
        .output()
        .unwrap();
    assert!(get_res.status.success());
    assert_eq!(String::from_utf8_lossy(&get_res.stdout).trim(), "10");

    // Mutate timeout
    let set_res = Command::new(bin)
        .args([
            "-C",
            tmp_path,
            "set",
            "session",
            "session.socket-wait-timeout",
            "15",
        ])
        .output()
        .unwrap();
    assert!(set_res.status.success());

    let get_res2 = Command::new(bin)
        .args([
            "-C",
            tmp_path,
            "get",
            "session",
            "session.socket-wait-timeout",
        ])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&get_res2.stdout).trim(), "15");
}

#[test]
fn test_cli_layered_defaults_and_reset() {
    let tmp = tempdir().unwrap();
    let defaults_dir = tmp.path().join("defaults");
    let user_dir = tmp.path().join("user");
    fs::create_dir_all(&defaults_dir).unwrap();
    fs::create_dir_all(&user_dir).unwrap();

    fs::write(
        defaults_dir.join("shell.kdl"),
        "bar {\n    position \"top\"\n    size 32.0\n}\n",
    )
    .unwrap();
    // User file has a comment and overrides bar.size and bar.position
    fs::write(
        user_dir.join("shell.kdl"),
        "// Keep my comment\nbar {\n    position \"left\" // keep inline\n    size 42.0\n}\n",
    )
    .unwrap();

    let bin = env!("CARGO_BIN_EXE_conchy-config");
    let run = |args: &[&str]| {
        Command::new(bin)
            .args(args)
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env("CONCHY_DEFAULTS_DIR", &defaults_dir)
            .output()
            .unwrap()
    };

    let user_path = user_dir.to_str().unwrap();
    let pos = run(&["-C", user_path, "get", "shell", "bar.position"]);
    assert!(pos.status.success());
    assert_eq!(String::from_utf8_lossy(&pos.stdout).trim(), "left");

    let size = run(&["-C", user_path, "get", "shell", "bar.size"]);
    assert!(size.status.success());
    assert_eq!(String::from_utf8_lossy(&size.stdout).trim(), "42");

    // Resetting bar.position exposes factory default and updates on factory change
    let reset_pos = run(&["-C", user_path, "reset", "shell", "bar.position"]);
    assert!(reset_pos.status.success());
    let pos_factory = run(&["-C", user_path, "get", "shell", "bar.position"]);
    assert_eq!(String::from_utf8_lossy(&pos_factory.stdout).trim(), "top");

    // Updating factory defaults affects non-overridden keys, keeps user's override on bar.size
    fs::write(
        defaults_dir.join("shell.kdl"),
        "bar {\n    position \"bottom\"\n    size 36.0\n}\n",
    )
    .unwrap();
    let pos2 = run(&["-C", user_path, "get", "shell", "bar.position"]);
    assert_eq!(String::from_utf8_lossy(&pos2.stdout).trim(), "bottom");
    let size2 = run(&["-C", user_path, "get", "shell", "bar.size"]);
    assert_eq!(String::from_utf8_lossy(&size2.stdout).trim(), "42");

    let raw_mid = fs::read_to_string(user_dir.join("shell.kdl")).unwrap();
    assert!(raw_mid.contains("// Keep my comment"), "{raw_mid}");
    assert!(!raw_mid.contains("position"), "{raw_mid}");

    // Resetting the last override leaves no user file and exposes factory 36.0
    let reset = run(&["-C", user_path, "reset", "shell", "bar.size"]);
    assert!(reset.status.success());
    let size3 = run(&["-C", user_path, "get", "shell", "bar.size"]);
    assert_eq!(String::from_utf8_lossy(&size3.stdout).trim(), "36");
    assert!(!user_dir.join("shell.kdl").exists());
}

#[test]
fn test_cli_terminal_config() {
    let tmp = tempdir().unwrap();
    let tmp_path = tmp.path().to_str().unwrap();
    let bin = env!("CARGO_BIN_EXE_conchy-config");

    let run = |args: &[&str]| {
        Command::new(bin)
            .args(args)
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .output()
            .unwrap()
    };

    let init = run(&["-C", tmp_path, "init"]);
    assert!(init.status.success());
    assert!(tmp.path().join("terminal.kdl").exists());

    let fetch = run(&["-C", tmp_path, "get", "terminal", "fetch-mode"]);
    assert!(fetch.status.success());
    assert_eq!(String::from_utf8_lossy(&fetch.stdout).trim(), "3d-animated");

    let set_fetch = run(&["-C", tmp_path, "set", "terminal", "fetch-mode", "fastfetch"]);
    assert!(set_fetch.status.success());

    let set_herdr = run(&["-C", tmp_path, "set", "terminal", "auto-herdr", "false"]);
    assert!(set_herdr.status.success());

    let fetch_after = run(&["-C", tmp_path, "get", "terminal", "fetch-mode"]);
    assert_eq!(
        String::from_utf8_lossy(&fetch_after.stdout).trim(),
        "fastfetch"
    );
    let herdr_after = run(&["-C", tmp_path, "get", "terminal", "auto-herdr"]);
    assert_eq!(String::from_utf8_lossy(&herdr_after.stdout).trim(), "false");

    let raw = fs::read_to_string(tmp.path().join("terminal.kdl")).unwrap();
    assert!(raw.contains("Conchy OS - Terminal"), "{raw}");
    assert!(raw.contains("fetch-mode \"fastfetch\""), "{raw}");
    assert!(raw.contains("auto-herdr false"), "{raw}");
}
