use std::process::Command;

#[test]
fn frame_mode_emits_only_the_rendered_grid() {
    let output = Command::new(env!("CARGO_BIN_EXE_solaris-tty"))
        .args(["--frame", "scene=solar"])
        .output()
        .expect("run frame mode");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout.lines().count(),
        40,
        "frame height is the output contract"
    );
    for contaminant in ["details card", "collision trace", ":spawn", ":set"] {
        assert!(
            !stdout.contains(contaminant),
            "unexpected prose: {contaminant}"
        );
    }
}

#[test]
fn snapshot_writes_txt_and_ansi_deterministically() {
    let dir =
        std::env::temp_dir().join(format!("solaris-tty-snapshot-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let txt_path = dir.join("solar.txt");
    let ansi_path = dir.join("solar.ansi");

    for path in [&txt_path, &ansi_path] {
        let output = Command::new(env!("CARGO_BIN_EXE_solaris-tty"))
            .args(["snapshot", path.to_str().unwrap(), "scene=solar"])
            .output()
            .expect("run snapshot mode");
        assert!(output.status.success(), "{:?}", output);
        assert!(path.exists(), "expected {path:?} to be written");
    }
    let txt = std::fs::read_to_string(&txt_path).unwrap();
    assert_eq!(txt.lines().count(), 40);
    let ansi = std::fs::read_to_string(&ansi_path).unwrap();
    assert!(
        ansi.contains('\u{1b}'),
        "ansi snapshot should contain escape sequences"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn snapshot_rejects_unsupported_extension() {
    let output = Command::new(env!("CARGO_BIN_EXE_solaris-tty"))
        .args(["snapshot", "solar.png"])
        .output()
        .expect("run snapshot mode");
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("unsupported extension"), "{stderr}");
}
