//! Isolated application setup tests. All native paths and executables are synthetic.
use super::*;
use std::error::Error;
type TestResult = std::result::Result<(), Box<dyn Error>>;

fn spec(root: &Path, harness: Harness) -> std::result::Result<CaptureSetupSpec, Box<dyn Error>> {
    let home = root.join("home");
    let receiver = root.join("cutokyo receiver");
    let native_executable = root.join("native harness");
    fs::create_dir_all(&home)?;
    fs::write(&receiver, "#!/bin/sh\nprintf 'synthetic receiver\\n'\n")?;
    fs::write(
        &native_executable,
        "#!/bin/sh\nprintf 'synthetic native harness\\n'\n",
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        for path in [&receiver, &native_executable] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(CaptureSetupSpec {
        roots: InventoryRoots {
            claude: home.join(".claude"),
            codex: home.join(".codex"),
            opencode: home.join(".config/opencode"),
            antigravity: home.join(".gemini/config"),
            opencode_config: None,
            opencode_global: None,
            projects: Vec::new(),
            claude_mcp_config: None,
            home,
        },
        paths: Application::new().runtime_paths(
            Some(root.join("config/config.toml")),
            Some(root.join("private data")),
        )?,
        native_executable,
        receiver,
        version: match harness {
            Harness::ClaudeCode => claude_code::TESTED_CLAUDE_VERSION,
            Harness::Codex => codex::SUPPORTED_CODEX_VERSION,
            Harness::OpenCode => opencode::OBSERVED_OPENCODE_VERSION,
            Harness::Antigravity => "1.5.27",
        }
        .into(),
        harness,
    })
}

#[test]
fn a_preview_names_every_file_by_its_full_path() -> TestResult {
    let app = Application::new();
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Antigravity,
    ] {
        let root = tempfile::tempdir()?;
        let spec = spec(root.path(), harness)?;
        let files = match harness {
            Harness::ClaudeCode => vec![spec.roots.claude.join("settings.json")],
            Harness::Codex => vec![
                spec.roots.codex.join("hooks.json"),
                spec.roots.codex.join("config.toml"),
            ],
            Harness::OpenCode => vec![spec.roots.opencode.join("plugins").join("cutokyo.ts")],
            Harness::Antigravity => vec![spec.roots.antigravity.join("hooks.json")],
        };
        let plan = app.preview_capture_setup(spec, CaptureSetupOperation::Install)?;
        let targets = &plan.preview.targets;
        assert_eq!(targets.len(), files.len(), "{targets:?}");
        for (target, file) in targets.iter().zip(files) {
            assert!(
                target.starts_with(&format!("{} (", file.display())),
                "{target}"
            );
        }
    }
    Ok(())
}

/// Version 0.1.1 registered the `AppImage`'s temporary mount, which is gone after it closes.
#[test]
fn installed_capture_follows_a_moved_receiver() -> TestResult {
    let app = Application::new();
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Antigravity,
    ] {
        let root = tempfile::tempdir()?;
        let old = spec(root.path(), harness)?;
        let new = CaptureSetupSpec {
            receiver: root.path().join("bin/cutokyo"),
            version: "99.0.0".into(),
            ..old.clone()
        };
        fs::create_dir_all(root.path().join("bin"))?;
        fs::copy(&old.receiver, &new.receiver)?;
        let target = match harness {
            Harness::ClaudeCode => old.roots.claude.join("settings.json"),
            Harness::Codex => old.roots.codex.join("hooks.json"),
            Harness::OpenCode => old.roots.opencode.join("plugins/cutokyo.ts"),
            Harness::Antigravity => old.roots.antigravity.join("hooks.json"),
        };
        assert!(!app.refresh_moved_capture(new.clone())?);
        assert!(!target.exists(), "{harness:?} capture was never installed");

        let plan = app.preview_capture_setup(old.clone(), CaptureSetupOperation::Install)?;
        app.execute_capture_setup(&plan)?;
        assert!(!app.refresh_moved_capture(old.clone())?);
        fs::remove_file(&old.receiver)?;
        assert!(!app.capture_setup_verified(&new)?, "{harness:?}");
        assert!(app.refresh_moved_capture(new.clone())?, "{harness:?}");
        assert!(app.capture_setup_verified(&new)?, "{harness:?}");
        assert!(!app.refresh_moved_capture(new.clone())?);
        let installed = fs::read_to_string(&target)?;
        assert!(!installed.contains("cutokyo receiver"), "{harness:?}");

        let plan = app.preview_capture_setup(new, CaptureSetupOperation::Uninstall)?;
        app.execute_capture_setup(&plan)?;
        assert!(
            !fs::read_to_string(&target).is_ok_and(|text| text.contains("native-hook")),
            "{harness:?}"
        );
    }
    Ok(())
}

/// People and other tools edit these files; repair must bring capture back.
#[test]
fn repair_reinstalls_entries_that_were_edited_or_deleted() -> TestResult {
    let app = Application::new();
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Antigravity,
    ] {
        for deleted in [false, true] {
            let root = tempfile::tempdir()?;
            let spec = spec(root.path(), harness)?;
            let target = match harness {
                Harness::ClaudeCode => spec.roots.claude.join("settings.json"),
                Harness::Codex => spec.roots.codex.join("hooks.json"),
                Harness::OpenCode => spec.roots.opencode.join("plugins/cutokyo.ts"),
                Harness::Antigravity => spec.roots.antigravity.join("hooks.json"),
            };
            let install =
                app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Install)?;
            app.execute_capture_setup(&install)?;
            let text = fs::read_to_string(&target)?;
            if harness == Harness::OpenCode {
                if deleted {
                    fs::remove_file(&target)?;
                } else {
                    fs::write(&target, format!("{text}\n// edited\n"))?;
                }
            } else {
                let mut value: serde_json::Value = serde_json::from_str(&text)?;
                let hooks = if harness == Harness::Antigravity {
                    &mut value["cutokyo"]
                } else {
                    &mut value["hooks"]
                };
                let hooks = hooks.as_object_mut().ok_or("hooks")?;
                let event = hooks.keys().next().ok_or("event")?.clone();
                if deleted {
                    hooks.remove(&event);
                } else {
                    let edited = hooks[&event].to_string().replace("native-hook", "broken");
                    hooks.insert(event, serde_json::from_str(&edited)?);
                }
                fs::write(&target, serde_json::to_string_pretty(&value)?)?;
            }
            assert!(!app.capture_setup_verified(&spec).unwrap_or(false));
            let label = format!("{harness:?} deleted={deleted}");
            let repair = app
                .preview_capture_setup(spec.clone(), CaptureSetupOperation::Recover)
                .map_err(|error| format!("{label}: {error:?}"))?;
            let receipt = app
                .execute_capture_setup(&repair)
                .map_err(|error| format!("{label}: {error:?}"))?;
            assert!(receipt.verified && receipt.changed, "{label}");
            let again = app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Recover)?;
            assert!(!app.execute_capture_setup(&again)?.changed, "{label}");
        }
    }
    Ok(())
}

/// Someone removes the agent first and Cutokyo second.
#[test]
fn removal_does_not_need_the_harness() -> TestResult {
    let app = Application::new();
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Antigravity,
    ] {
        let root = tempfile::tempdir()?;
        let installed = spec(root.path(), harness)?;
        let plan = app.preview_capture_setup(installed.clone(), CaptureSetupOperation::Install)?;
        app.execute_capture_setup(&plan)?;
        let gone = CaptureSetupSpec {
            native_executable: installed.receiver.clone(),
            version: "unknown".into(),
            ..installed
        };
        let plan = app.preview_capture_setup(gone, CaptureSetupOperation::Uninstall)?;
        assert!(app.execute_capture_setup(&plan)?.changed, "{harness:?}");
    }
    Ok(())
}

/// Harnesses update themselves between any two setup calls.
#[test]
fn capture_setup_survives_a_harness_update() -> TestResult {
    let app = Application::new();
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Antigravity,
    ] {
        let root = tempfile::tempdir()?;
        let at = |version: &str| -> std::result::Result<_, Box<dyn std::error::Error>> {
            let mut spec = spec(root.path(), harness)?;
            spec.version = version.to_owned();
            Ok(spec)
        };
        let run =
            |version: &str, operation| -> std::result::Result<_, Box<dyn std::error::Error>> {
                let plan = app.preview_capture_setup(at(version)?, operation)?;
                Ok(app.execute_capture_setup(&plan)?)
            };
        let verified = |version: &str| -> std::result::Result<_, Box<dyn std::error::Error>> {
            let plan = app.preview_capture_setup(at(version)?, CaptureSetupOperation::Install)?;
            Ok(plan.preview.verified)
        };
        assert!(!verified("1.0.0")?);
        assert!(run("1.0.0", CaptureSetupOperation::Install)?.verified);
        assert!(verified("2.0.0")?, "{harness:?}");
        let refreshed = run("2.0.0", CaptureSetupOperation::Install)?;
        assert!(refreshed.verified);
        // The OpenCode plugin names the tested version, whichever one is installed.
        assert_eq!(
            refreshed.changed,
            harness != Harness::OpenCode,
            "{harness:?}"
        );
        assert!(
            run("3.0.0", CaptureSetupOperation::Uninstall)?.changed,
            "{harness:?}"
        );
        assert!(!verified("3.0.0")?, "{harness:?}");
    }
    Ok(())
}

#[test]
fn capture_setup_installs_verifies_and_restores_only_owned_native_configuration() -> TestResult {
    let app = Application::new();
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Antigravity,
    ] {
        let root = tempfile::tempdir()?;
        let spec = spec(root.path(), harness)?;
        let target = match harness {
            Harness::ClaudeCode => spec.roots.claude.join("settings.json"),
            Harness::Codex => spec.roots.codex.join("hooks.json"),
            Harness::OpenCode => spec.roots.opencode.join("opencode.json"),
            Harness::Antigravity => spec.roots.antigravity.join("hooks.json"),
        };
        fs::create_dir_all(target.parent().ok_or("target parent")?)?;
        let original = "{\n  \"unrelated\"  : {\"keep\": true},\n  \"user-only\"  : \"KEEP THIS BYTE LAYOUT\"\n}\n";
        fs::write(&target, original)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o640))?;
        }
        let plan = app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Install)?;
        assert!(!plan.preview.verified);
        assert!(
            !spec.paths.data_dir.exists(),
            "preview must not create app state"
        );
        let receipt = app.execute_capture_setup(&plan)?;
        assert!(receipt.verified);
        assert!(
            fs::read_to_string(&target)?.contains("\"user-only\"  : \"KEEP THIS BYTE LAYOUT\""),
            "installation must preserve unmanaged bytes before cleanup"
        );
        let repeat = app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Install)?;
        assert!(repeat.preview.verified);
        assert!(!app.execute_capture_setup(&repeat)?.changed);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o640);
            assert_eq!(
                fs::metadata(&spec.paths.data_dir)?.permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(spec.paths.data_dir.join("capture-setup"))?
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
        if harness == Harness::OpenCode {
            let plugin = fs::read_to_string(spec.roots.opencode.join("plugins/cutokyo.ts"))?;
            assert!(
                plugin.contains(
                    &serde_json::Value::String(spec.paths.spool_dir.to_string_lossy().into())
                        .to_string()
                )
            );
            assert!(!plugin.contains("function unusedDefaultSpoolRoot"));
        }
        let remove = app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Uninstall)?;
        assert!(!app.execute_capture_setup(&remove)?.verified);
        assert_eq!(fs::read_to_string(&target)?, original);
    }
    Ok(())
}

#[test]
fn capture_setup_snapshot_binds_native_config_and_receiver_and_native_executable() -> TestResult {
    let app = Application::new();
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Antigravity,
    ] {
        let root = tempfile::tempdir()?;
        let spec = spec(root.path(), harness)?;
        let plan = app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Install)?;
        fs::write(&spec.receiver, "#!/bin/sh\nexit 0\n")?;
        assert!(app.execute_capture_setup(&plan).is_err());
        assert!(!spec.paths.data_dir.exists());
        let plan = app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Install)?;
        fs::write(&spec.native_executable, "#!/bin/sh\nexit 0\n")?;
        assert!(
            app.execute_capture_setup(&plan).is_err(),
            "native executable edits must independently expire the plan"
        );
        assert!(!spec.paths.data_dir.exists());
        let plan = app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Install)?;
        let target = match harness {
            Harness::ClaudeCode => spec.roots.claude.join("settings.json"),
            Harness::Codex => spec.roots.codex.join("config.toml"),
            Harness::OpenCode => spec.roots.opencode.join("opencode.json"),
            Harness::Antigravity => spec.roots.antigravity.join("hooks.json"),
        };
        fs::create_dir_all(target.parent().ok_or("target parent")?)?;
        fs::write(
            &target,
            if harness == Harness::Codex {
                "user = true\n"
            } else {
                "{}\n"
            },
        )?;
        assert!(app.execute_capture_setup(&plan).is_err());
        assert!(!spec.paths.data_dir.exists());
    }
    Ok(())
}

#[test]
fn capture_setup_additive_opencode_global_config_edit_expires_preview() -> TestResult {
    let root = tempfile::tempdir()?;
    let app = Application::new();
    let mut spec = spec(root.path(), Harness::OpenCode)?;
    let global = root.path().join("additional-global");
    fs::create_dir_all(&global)?;
    fs::write(global.join("opencode.json"), "{\"unrelated\":true}\n")?;
    spec.roots.opencode_global = Some(global.clone());
    let plan = app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Install)?;
    fs::write(global.join("opencode.json"), "{\"unrelated\":false}\n")?;
    assert!(app.execute_capture_setup(&plan).is_err());
    assert!(!spec.paths.data_dir.exists());
    assert!(!spec.roots.opencode.join("plugins/cutokyo.ts").exists());
    assert_eq!(
        fs::read_to_string(global.join("opencode.json"))?,
        "{\"unrelated\":false}\n"
    );
    Ok(())
}

#[test]
fn capture_setup_recovery_without_intent_never_installs() -> TestResult {
    let app = Application::new();
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Antigravity,
    ] {
        let root = tempfile::tempdir()?;
        let spec = spec(root.path(), harness)?;
        let plan = app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Recover)?;
        let receipt = app.execute_capture_setup(&plan)?;
        assert!(!receipt.verified);
        assert!(!receipt.changed);
        assert!(!spec.roots.claude.exists());
        assert!(!spec.roots.codex.exists());
        assert!(!spec.roots.opencode.exists());
        assert!(!spec.roots.antigravity.exists());
        assert!(
            !spec.paths.data_dir.exists(),
            "no-op recovery must not create private roots"
        );
        let remove = app.preview_capture_setup(spec.clone(), CaptureSetupOperation::Uninstall)?;
        assert!(!app.execute_capture_setup(&remove)?.changed);
        assert!(
            !spec.paths.data_dir.exists(),
            "missing-state cleanup must be a genuine no-op"
        );
    }
    Ok(())
}

#[test]
fn capture_setup_accepts_any_version_but_refuses_nonexecutable_receivers() -> TestResult {
    let root = tempfile::tempdir()?;
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Antigravity,
    ] {
        for version in ["0.0.1", "99.0.0"] {
            let mut spec = spec(root.path(), harness)?;
            spec.version = version.into();
            assert!(
                Application::new()
                    .preview_capture_setup(spec, CaptureSetupOperation::Install)
                    .is_ok(),
                "{harness:?} {version} must be installable"
            );
        }
    }
    let mut spec = spec(root.path(), Harness::ClaudeCode)?;
    spec.version = String::new();
    assert!(
        Application::new()
            .preview_capture_setup(spec.clone(), CaptureSetupOperation::Install)
            .is_err()
    );
    spec.version = claude_code::TESTED_CLAUDE_VERSION.into();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&spec.receiver, fs::Permissions::from_mode(0o600))?;
        assert!(
            Application::new()
                .preview_capture_setup(spec.clone(), CaptureSetupOperation::Install)
                .is_err()
        );
        fs::set_permissions(&spec.receiver, fs::Permissions::from_mode(0o700))?;
        fs::set_permissions(&spec.native_executable, fs::Permissions::from_mode(0o600))?;
        assert!(
            Application::new()
                .preview_capture_setup(spec, CaptureSetupOperation::Install)
                .is_err()
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn capture_setup_refuses_symlink_ancestors_before_native_mutation() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut spec = spec(root.path(), Harness::ClaudeCode)?;
    let outside = root.path().join("outside");
    fs::create_dir_all(&outside)?;
    let link = root.path().join("linked");
    std::os::unix::fs::symlink(&outside, &link)?;
    spec.roots.claude = link.join("native");
    assert!(
        Application::new()
            .preview_capture_setup(spec.clone(), CaptureSetupOperation::Install)
            .is_err()
    );
    assert_eq!(fs::read_dir(&outside)?.count(), 0);
    assert!(!spec.paths.data_dir.exists());
    Ok(())
}

#[test]
fn cmd_join_quotes_every_argument_and_refuses_unpassable_characters() -> TestResult {
    let argv = [
        r"C:\Users\Joe Smith\cutokyo.exe".to_owned(),
        "--data-dir".to_owned(),
        r"C:\a&b\(data)".to_owned(),
    ];
    assert_eq!(
        super::cmd_join(&argv)?,
        r#""C:\Users\Joe Smith\cutokyo.exe" "--data-dir" "C:\a&b\(data)""#
    );
    for bad in [r#"C:\a"b"#, r"C:\100%done"] {
        assert!(super::cmd_join(&[bad.to_owned()]).is_err());
    }
    Ok(())
}

#[test]
fn windows_shell_join_refuses_what_powershell_would_expand() -> TestResult {
    assert_eq!(
        super::windows_shell_join(&[r"C:\Joe Smith\cutokyo.exe".to_owned(), "x".to_owned()])?,
        r#"popd ; & "C:\Joe Smith\cutokyo.exe" "x""#
    );
    for bad in [r"C:\$home", r"C:\a`b", r"C:\100%done"] {
        assert!(super::windows_shell_join(&[bad.to_owned()]).is_err());
    }
    Ok(())
}

/// Runs a hook command in both shells Codex uses on Windows: PowerShell with
/// `-Command`, and `cmd.exe /C` with the whole line wrapped in one more pair of quotes.
#[cfg(windows)]
#[test]
fn codex_hook_command_runs_under_both_windows_shells() -> TestResult {
    use std::os::windows::process::CommandExt as _;
    let root = tempfile::tempdir()?;
    let folder = root.path().join("hook dir & (spaces)");
    fs::create_dir_all(&folder)?;
    let system = std::env::var_os("SystemRoot").ok_or("SystemRoot missing")?;
    let program = folder.join("echo tool.exe");
    fs::copy(
        Path::new(&system).join("System32").join("cmd.exe"),
        &program,
    )?;
    let argv = [
        program.to_str().ok_or("utf-8")?.to_owned(),
        "/c".to_owned(),
        "echo".to_owned(),
        "reached with spaces".to_owned(),
    ];
    let command_line = super::windows_shell_join(&argv)?;
    let comspec = std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into());
    let cmd = std::process::Command::new(comspec)
        .arg("/C")
        .raw_arg(format!("\"{command_line}\""))
        .output()?;
    let powershell = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &command_line])
        .output()?;
    for output in [cmd, powershell] {
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("reached with spaces"));
    }
    Ok(())
}
