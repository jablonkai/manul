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
    for unexpected in ["com.apple.Safari", "SomeApp", "Chrome", ".bazel"] {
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
