use super::*;

#[cfg(unix)]
fn dry_run_cleanup(config_toml: Option<&str>) -> String {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    for rel in [
        "Library/Caches/deno",
        "Library/Caches/com.apple.Safari",
        "Library/Caches/SomeApp",
        "Library/Caches/Google/AndroidStudio2024.1",
        "Library/Caches/Google/Chrome",
        ".gradle/caches",
        ".bazel/bin",
        ".m2/repository",
        ".cocoapods/repos",
    ] {
        fs::create_dir_all(home.join(rel)).unwrap();
    }
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(&bin.join("docker"), "#!/bin/sh\nexit 0\n");
    make_executable(&bin.join("poetry"), "#!/bin/sh\nexit 0\n");
    if let Some(text) = config_toml {
        fs::write(config.join("config.toml"), text).unwrap();
    }
    let output = manul()
        .env("HOME", &home)
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["--dry-run", "--only", "cleanup"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[cfg(unix)]
#[test]
fn cleanup_targets_only_curated_cache_paths() {
    let stdout = dry_run_cleanup(None);
    for expected in [
        "rm -rf ~/Library/Caches/deno",
        "rm -rf ~/Library/Caches/Google/AndroidStudio2024.1",
        "rm -rf ~/.gradle/caches",
    ] {
        assert!(stdout.contains(expected), "missing {expected}: {stdout}");
    }
    for unexpected in [
        "com.apple.Safari",
        "SomeApp",
        "Chrome",
        ".bazel",
        ".m2",
        ".cocoapods",
    ] {
        assert!(
            !stdout.contains(unexpected),
            "non-curated cache {unexpected} must not be removed: {stdout}"
        );
    }
}

#[cfg(unix)]
#[test]
fn cleanup_docker_prune_is_opt_in() {
    let stdout = dry_run_cleanup(None);
    assert!(
        stdout.contains("docker system prune -f — disabled"),
        "docker prune must be skipped by default: {stdout}"
    );

    let stdout = dry_run_cleanup(Some("[cleanup]\ndocker = true\n"));
    assert!(stdout.contains("docker system prune -f"), "{stdout}");
    assert!(
        !stdout.contains("disabled"),
        "docker prune must run when enabled: {stdout}"
    );
}

#[cfg(unix)]
#[test]
fn cleanup_poetry_clears_every_named_cache() {
    let stdout = dry_run_cleanup(None);
    assert!(
        stdout.contains("poetry cache clear --all -n ."),
        "poetry cache clear needs a cache name: {stdout}"
    );
}

#[cfg(unix)]
#[test]
fn cleanup_removes_verified_caches_and_refuses_symlinks_outside_home() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let outside = dir.path().join("outside");
    let log = dir.path().join("rm.log");
    for d in [&bin, &config, &outside] {
        fs::create_dir_all(d).unwrap();
    }
    for rel in [
        "Library/Caches/deno",
        "Library/Caches/Google/AndroidStudio2024.1",
        ".gradle",
    ] {
        fs::create_dir_all(home.join(rel)).unwrap();
    }
    // A curated cache directory and an Android Studio cache that both
    // resolve outside $HOME must be refused, never handed to `rm`.
    std::os::unix::fs::symlink(&outside, home.join(".gradle/caches")).unwrap();
    std::os::unix::fs::symlink(
        &outside,
        home.join("Library/Caches/Google/AndroidStudioEvil"),
    )
    .unwrap();
    // The fake `rm` logs its argv (one argument per line, then a separator)
    // instead of deleting anything.
    make_executable(
        &bin.join("rm"),
        &format!(
            "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done >> '{log}'\necho -- >> '{log}'\n",
            log = log.display()
        ),
    );
    let output = manul()
        .env("HOME", &home)
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["--only", "cleanup"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let log = fs::read_to_string(&log).unwrap();
    let mut invocations: Vec<String> = log
        .split("--\n")
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    invocations.sort();
    let mut expected: Vec<String> = [
        "Library/Caches/deno",
        "Library/Caches/Google/AndroidStudio2024.1",
    ]
    .iter()
    .map(|rel| format!("-rf\n{}\n", home.join(rel).display()))
    .collect();
    expected.sort();
    assert_eq!(invocations, expected, "unexpected rm argv: {log}");

    for refused in [
        "rm -rf ~/.gradle/caches — refusing: target is not a verified descendant of $HOME",
        "rm -rf ~/Library/Caches/Google/AndroidStudioEvil — refusing: target is not a verified descendant of $HOME",
    ] {
        assert!(stdout.contains(refused), "missing {refused}: {stdout}");
    }
    assert!(outside.is_dir());
}

#[cfg(unix)]
#[test]
fn cleanup_tools_run_from_home_not_caller_directory() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let caller = dir.path().join("project");
    let log = dir.path().join("cwd.log");
    for d in [&home, &bin, &config, &caller] {
        fs::create_dir_all(d).unwrap();
    }
    let script = format!(
        "#!/bin/sh\necho \"$(basename \"$0\") $(pwd -P)\" >> '{}'\n",
        log.display()
    );
    for tool in ["npm", "pnpm", "yarn", "poetry", "gem", "dotnet", "pip"] {
        make_executable(&bin.join(tool), &script);
    }
    let output = manul()
        .current_dir(&caller)
        .env("HOME", &home)
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .args(["--only", "cleanup"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let log = fs::read_to_string(&log).unwrap();
    let home = home.canonicalize().unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 7, "every fake tool must run: {log}");
    for line in lines {
        assert!(
            line.ends_with(&format!(" {}", home.display())),
            "cleanup tool must run from $HOME: {line}"
        );
    }
}
