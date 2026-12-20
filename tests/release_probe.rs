//! The release target this repository declares (`release-targets.toml`) and the probe
//! that answers for it, run as onevcs runs it: a direct subprocess from the repository
//! root with only `PATH` and `HOME`. Git's own `url.<base>.insteadOf`, in that `HOME`,
//! stands a local repository in for the GitHub one, so the shipped script runs unchanged
//! and offline.
#![cfg(unix)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Output;

use tempfile::TempDir;

mod common;
use common::command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn declaration() -> toml::Table {
    std::fs::read_to_string(root().join("release-targets.toml"))
        .expect("the declaration is at the repository root")
        .parse()
        .expect("the declaration is TOML")
}

fn git(home: &Path, repository: &Path, args: &[&str]) {
    let out = command("git")
        .current_dir(repository)
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// A home whose git reads `repository` wherever the crate's own repository is named.
fn home_reading(repository: &Path) -> TempDir {
    let home = TempDir::new().unwrap();
    let config = format!(
        "[url \"file://{}\"]\n\tinsteadOf = {}\n",
        repository.display(),
        env!("CARGO_PKG_REPOSITORY"),
    );
    std::fs::write(home.path().join(".gitconfig"), config).unwrap();
    home
}

/// Runs the declared probe for `id` against a repository holding `tags`.
fn probe(id: &str, tags: &[&str]) -> Output {
    let repository = TempDir::new().unwrap();
    let home = home_reading(repository.path());
    git(home.path(), repository.path(), &["init", "-q"]);
    git(
        home.path(),
        repository.path(),
        &["commit", "-q", "--allow-empty", "-m", "release"],
    );
    for tag in tags {
        // Annotated, so the repository also advertises each tag's peeled `^{}` ref.
        git(home.path(), repository.path(), &["tag", "-m", tag, tag]);
    }
    run_probe(home.path(), &[id])
}

fn run_probe(home: &Path, args: &[&str]) -> Output {
    let path = std::env::var_os("PATH").expect("PATH is set");
    run_probe_on(&path, home, args)
}

fn run_probe_on(path: &OsStr, home: &Path, args: &[&str]) -> Output {
    let declared = declaration();
    let script = declared["probe"].as_str().expect("a probe is declared");
    command(root().join(script))
        .current_dir(root())
        .env_clear()
        .env("PATH", path)
        .env("HOME", home)
        .args(args)
        .output()
        .expect("the declared probe is executable")
}

fn stdout(out: &Output) -> &str {
    std::str::from_utf8(&out.stdout).expect("stdout is UTF-8")
}

fn assert_not_answered(out: &Output, reason: &str) {
    assert!(!out.status.success(), "{out:?}");
    assert_eq!(stdout(out), "", "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(reason) && stderr.contains("ACTION:"),
        "{stderr}"
    );
}

#[test]
fn the_declared_target_answers_the_newest_release_tag() {
    let declared = declaration();
    let targets = declared["target"].as_array().unwrap();
    assert_eq!(targets.len(), 1);
    // Literal on purpose: consumers in other repositories wait on these two values.
    assert_eq!(targets[0]["id"].as_str(), Some("release:screencomp"));
    assert_eq!(targets[0]["name"].as_str(), Some("github-release"));

    // 0.10.0 is newest by version but not as text; the rest are not `vX.Y.Z`.
    let tags = [
        "v0.10.0",
        "v0.9.12",
        "v0.2.0",
        "v0",
        "v1.0.0-rc.1",
        "v1.0",
        "version-9.9.9",
    ];
    let out = probe("release:screencomp", &tags);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(stdout(&out), "0.10.0\n");
}

#[test]
fn the_gate_reruns_this_suite_when_the_declared_probe_changes() {
    let project = std::fs::read_to_string(root().join("tools/release-target/project.json"))
        .expect("the release-target project is defined");
    let project: serde_json::Value = serde_json::from_str(&project).expect("it is JSON");
    let probe = declaration()["probe"].as_str().unwrap().to_owned();
    let inputs = project["namedInputs"]["default"].as_array().unwrap();
    let wanted = format!("{{workspaceRoot}}/{probe}");
    assert!(
        inputs.iter().any(|input| *input == wanted.as_str()),
        "tools/release-target/project.json does not list {wanted}: {inputs:?}"
    );
}

#[test]
fn no_release_tag_is_answered_as_no_release_yet() {
    let out = probe("release:screencomp", &["v0"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(stdout(&out), "");
}

#[test]
fn an_unknown_target_is_not_answered() {
    let out = probe("crate:screencomp", &["v0.1.0"]);
    assert_not_answered(&out, "'crate:screencomp' is not a release target");
}

#[test]
fn an_unreadable_repository_is_not_answered() {
    // Never an empty answer, which would read as "nothing is released yet".
    let gone = TempDir::new().unwrap().path().join("gone");
    let home = home_reading(&gone);
    let out = run_probe(home.path(), &["release:screencomp"]);
    assert_not_answered(&out, "git could not read the tags");
}

#[test]
fn anything_but_one_target_id_is_a_usage_error() {
    let home = TempDir::new().unwrap();
    for args in [&[][..], &["release:screencomp", "extra"]] {
        let out = run_probe(home.path(), args);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert_not_answered(&out, "expected one target id");
    }
}

#[test]
fn a_host_that_cannot_pick_the_newest_tag_is_not_answered() {
    let repository = TempDir::new().unwrap();
    let home = home_reading(repository.path());
    git(home.path(), repository.path(), &["init", "-q"]);
    // A `sort` that fails, ahead of the host's own.
    let broken = TempDir::new().unwrap();
    std::os::unix::fs::symlink("/usr/bin/false", broken.path().join("sort")).unwrap();
    let mut path = broken.path().as_os_str().to_owned();
    path.push(":");
    path.push(std::env::var_os("PATH").expect("PATH is set"));
    let out = run_probe_on(&path, home.path(), &["release:screencomp"]);
    assert_not_answered(&out, "could not pick the newest version");
}
