//! Contract tests over the shipped visual-docs surfaces: the composite actions,
//! the reusable workflow, the scripts they run, and every documented or synced
//! copy of the capture invocation (README, `examples/`, `demo/`, `sync-demo.yml`).
//!
//! They live in the `screencomp` crate, so its `test` target (and the coverage
//! aggregate) runs them with the rest of the suite, and they are also the
//! `visual-docs-actions` project's `test` target (`cargo nextest run -p
//! screencomp --test actions`), so a change confined to those files reruns them
//! without reaching the crate's own suite.
// llmlint: ignore-file[tests_mirror_real_usage] The visual-docs acceptance test intentionally extracts and composes the shipped action's fetch/build blocks: GitHub exposes no offline composite-action runner, and executing these exact blocks together is the requested CI-path boundary without remote side effects.

use std::path::{Path, PathBuf};

use clap::Parser as _;
use screencomp::{AppError, Cli, run};
use tempfile::TempDir;

mod common;
use common::command;

#[cfg(unix)]
fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

#[cfg(unix)]
fn baseline() -> PathBuf {
    fixtures().join("baseline")
}

#[cfg(unix)]
fn current() -> PathBuf {
    fixtures().join("current")
}

fn path_str(path: &Path) -> String {
    path.to_str().expect("fixture path is UTF-8").to_owned()
}

/// Parse `args` and run, capturing stdout. Panics if argument parsing fails so
/// tests of successful parsing stay terse.
fn invoke(args: &[&str]) -> (Result<i32, AppError>, String) {
    let cli = Cli::try_parse_from(args).expect("arguments parse");
    let mut out = Vec::new();
    let result = run(cli, &mut out);
    (result, String::from_utf8(out).expect("stdout is UTF-8"))
}

#[test]
fn init_caller_matches_the_reusable_workflow_interface() {
    // The scaffolded caller must stay consistent with the reusable workflow this
    // repo ships: a rename of an input/secret there (or moving the file) would
    // silently break every consumer's `init` output, and actionlint never lints
    // the runtime-generated caller, so guard the interface here.
    let dir = TempDir::new().unwrap();
    let root = path_str(dir.path());
    invoke(&["screencomp", "init", "--dir", &root]).0.unwrap();
    let caller =
        std::fs::read_to_string(dir.path().join(".github/workflows/visual-docs.yml")).unwrap();

    let reusable_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(".github/workflows/visual-docs-reusable.yml");
    let reusable = std::fs::read_to_string(&reusable_path)
        .expect("the reusable workflow the caller references must exist in this repo");

    assert!(
        caller.contains(".github/workflows/visual-docs-reusable.yml@"),
        "{caller}"
    );

    // Every `with:` input the caller passes is declared by the reusable workflow
    // (both indent inputs six spaces under their respective blocks). The strict
    // scaffold opts into `fail-on-drift` and `gh-pages-maintenance` explicitly, so
    // both must stay real inputs.
    for input in [
        "capture-command",
        "fail-on-drift",
        "gh-pages-maintenance",
        "gh-pages-history-versions",
    ] {
        let decl = format!("\n      {input}:");
        assert!(
            reusable.contains(&decl),
            "reusable workflow missing input {input}"
        );
        assert!(
            caller.contains(&decl),
            "caller stopped passing input {input}"
        );
    }
    // The strict scaffold does not auto-push the manifest, so it wires no
    // push-token; the secret stays declared for consumers who opt into
    // CI auto-accept (update-manifest: true).
    assert!(
        reusable.contains("\n      push-token:"),
        "reusable workflow missing secret push-token"
    );

    // gh-pages stays bounded only if the caller forwards the maintenance
    // triggers AND the reusable workflow has the jobs that act on them. Both
    // halves must move together or the bound silently breaks.
    assert!(
        caller.contains("closed]") && caller.contains("schedule:") && caller.contains("cron:"),
        "caller stopped forwarding the gh-pages cleanup/prune triggers:\n{caller}"
    );
    assert!(
        reusable.contains("cleanup-preview:") && reusable.contains("prune-history:"),
        "reusable workflow missing the gh-pages cleanup/prune jobs"
    );
}

#[test]
fn reusable_workflow_floats_its_own_action_pins() {
    // The reusable workflow references screencomp's own actions (install,
    // visual-docs, visual-docs-pages, visual-docs-aggregate, gh-pages-maintenance)
    // by the floating major tag `@v0`, which each release advances to itself
    // (release.yml). `uses:` can't interpolate a ref, so an exact `@vX.Y.Z` pin
    // would silently go stale every release and a brand-new action can't be
    // referenced before it ships — `@v0` sidesteps both. Guard against a
    // regression back to exact pins.
    let reusable = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".github/workflows/visual-docs-reusable.yml"),
    )
    .unwrap();

    let mut actions = std::collections::BTreeSet::new();
    for line in reusable.lines() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        let Some((_, after)) = line.split_once("uses: nickderobertis/screencomp") else {
            continue;
        };
        let Some((action, ref_part)) = after.split_once('@') else {
            continue;
        };
        let pin: String = ref_part
            .chars()
            .take_while(|c| !c.is_whitespace())
            .collect();
        actions.insert(action.to_owned());
        assert_eq!(
            pin, "v0",
            "internal action ref `@{pin}` should float on `@v0`, not an exact pin \
             (which goes stale every release): {line}"
        );
    }
    for action in [
        "",
        "/visual-docs",
        "/visual-docs-pages",
        "/visual-docs-aggregate",
        "/gh-pages-maintenance",
    ] {
        assert!(
            actions.contains(action),
            "the reusable workflow no longer references screencomp{action}@v0; found {actions:?}"
        );
    }
}

// The reusable workflow's embedded validation shell runs only on GitHub's Linux
// runners; this test drives that snippet through `bash`, so it is scoped to Unix.
// git-bash on the Windows CI runner rejects valid input for reasons that never
// occur in the Linux-only workflow, and the screencomp CLI itself stays fully
// covered on Windows by the other tests.
#[cfg(unix)]
#[test]
fn reusable_workflow_preserves_independent_affected_project_lanes() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let reusable =
        std::fs::read_to_string(root.join(".github/workflows/visual-docs-reusable.yml")).unwrap();
    let action = std::fs::read_to_string(root.join("visual-docs/action.yml")).unwrap();

    for contract in [
        "projects: ${{ needs.affected.outputs.projects }}",
        "SCREENCOMP_PROJECT: ${{ matrix.project }}",
        "current: ${{ matrix.current }}",
        "manifest: ${{ matrix.manifest }}",
        "project: ${{ matrix.project }}",
    ] {
        assert!(
            reusable.contains(contract),
            "affected-project workflow contract missing `{contract}`"
        );
    }
    assert!(
        reusable.contains(
            "matrix.project && format('screencomp-shots-{0}-{1}', matrix.project, matrix.arch)"
        ),
        "project artifacts must be independently addressed"
    );
    assert!(
        reusable.contains("format('screencomp-shots-{0}', matrix.arch)"),
        "the single-capture artifact name must remain backward compatible"
    );
    assert!(
        reusable.contains("path: shots") && reusable.contains("max-parallel: 1"),
        "artifact transfer must preserve shots/ roots and report writes must be serialized"
    );
    assert!(
        action.contains("screencomp-${project}${arch:+-${arch}}")
            && action.contains("subpath=\"/${project}${subpath}\"")
            && action.contains("shots/baseline/${project}/${arch}.json"),
        "composite action must isolate each project's comment, gallery, and baseline"
    );
    for unsafe_interpolation in [
        "manifest='${{ inputs.manifest }}'",
        "--title '${{ inputs.gallery-title }}'",
        "--current '${{ inputs.current }}'",
        "base_ref='${{ inputs.comment-base-ref }}'",
    ] {
        assert!(
            !action.contains(unsafe_interpolation),
            "dynamic action input remains interpolated into shell source: {unsafe_interpolation}"
        );
    }
    assert!(
        action.contains("GALLERY_TITLE: ${{ inputs.gallery-title }}")
            && action
                .contains("args=(--input \"$CURRENT\" --output site --title \"$GALLERY_TITLE\")"),
        "dynamic action fields must cross into shell through env and quoted argv"
    );

    // Execute the workflow's exact jq validation block, not a reimplementation,
    // so malformed runtime matrices fail at the same boundary the action uses.
    let validation_start = reusable
        .find("          projects=\"$PROJECTS_INPUT\"")
        .unwrap();
    let validation_end = reusable[validation_start..]
        .find("          combined=")
        .map(|offset| validation_start + offset)
        .unwrap();
    let validation = reusable[validation_start..validation_end]
        .lines()
        .map(|line| line.strip_prefix("          ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n");
    // Feed the snippet to bash as source (`-c`), never as a filesystem path:
    // a temp-file path handed to `bash` is a Windows backslash path the runner's
    // bash cannot resolve, so the script would silently fail for every input.
    let validation_script = format!("set -euo pipefail\n{validation}");
    let dir = TempDir::new().unwrap();

    for projects in [
        r#"[{"id":"shop","current":"/tmp/shots"}]"#,
        r#"[{"id":"shop","current":"captures/shop"}]"#,
        r#"[{"id":"shop","verify":"shots/../secrets"}]"#,
        r#"[{"id":"shop","manifest":""}]"#,
        r#"[{"id":"bad/id"}]"#,
        r#"[{"id":""}]"#,
        r#"[{"id":"shop"},{"id":"shop"}]"#,
    ] {
        assert!(
            !command("bash")
                .arg("-c")
                .arg(&validation_script)
                .env("PROJECTS_INPUT", projects)
                .status()
                .unwrap()
                .success(),
            "workflow accepted invalid projects: {projects}"
        );
    }
    assert!(
        command("bash")
            .arg("-c")
            .arg(&validation_script)
            .env(
                "PROJECTS_INPUT",
                r#"[{"id":"shop","current":"shots/current/shop's","manifest":"baselines/shop's/x86_64.json","gallery-title":"Shop's screenshots"}]"#,
            )
            .status()
            .unwrap()
            .success(),
        "workflow rejected a valid affected project"
    );

    // upload-artifact stores the contents of `path: shots`; download-artifact
    // restores those contents at `path: shots`. Exercise that boundary with a
    // non-default per-project root and verify report sees the same file.
    let capture = dir.path().join("capture");
    let report = dir.path().join("report");
    let custom = capture.join("shots/custom/shop/x86_64");
    std::fs::create_dir_all(&custom).unwrap();
    std::fs::write(custom.join("captures.json"), b"{\"schema\":1,\"shots\":[]}").unwrap();
    // Mirror upload-artifact(path: shots) -> download-artifact(path: shots) with a
    // cross-platform recursive copy; a `cp` shell-out is not on the Windows PATH
    // and its `\`-separated destination is not a POSIX path.
    copy_tree(&capture.join("shots"), &report.join("shots"));
    assert_eq!(
        std::fs::read(report.join("shots/custom/shop/x86_64/captures.json")).unwrap(),
        b"{\"schema\":1,\"shots\":[]}"
    );

    // Execute the composite action's exact gallery shell with hostile apostrophes.
    // Values arrive through env and remain single argv values instead of becoming
    // shell source.
    let gallery_step = action.find("    - name: Build gallery").unwrap();
    let gallery_run = action[gallery_step..].find("      run: |\n").unwrap()
        + gallery_step
        + "      run: |\n".len();
    let gallery_end = action[gallery_run..]
        .find("\n    - name:")
        .map(|offset| gallery_run + offset)
        .unwrap();
    let gallery_script = action[gallery_run..gallery_end]
        .lines()
        .map(|line| line.strip_prefix("        ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n");
    let calls = dir.path().join("gallery-args");
    let executable = format!(
        "#!/usr/bin/env bash\nscreencomp() {{ printf '%s\\n' \"$@\" >\"$CALLS\"; }}\n{gallery_script}"
    );
    assert!(
        command("bash")
            .arg("-c")
            .arg(&executable)
            .env("CALLS", &calls)
            .env("CURRENT", "shots/current/shop's")
            .env("ARCH", "x86_64")
            .env("GALLERY_TITLE", "Shop's screenshots")
            .env("BASELINE_FOUND", "")
            .env("BASELINE_PATH", "")
            .status()
            .unwrap()
            .success()
    );
    let args = std::fs::read_to_string(&calls).unwrap();
    assert!(args.lines().any(|arg| arg == "shots/current/shop's"));
    assert!(args.lines().any(|arg| arg == "Shop's screenshots"));
    assert!(!args.lines().any(|arg| arg == "--baseline"));

    assert!(
        command("bash")
            .arg("-c")
            .arg(&executable)
            .env("CALLS", &calls)
            .env("CURRENT", "shots/current/shop's")
            .env("ARCH", "x86_64")
            .env("GALLERY_TITLE", "Shop's screenshots")
            .env("BASELINE_FOUND", "true")
            .env("BASELINE_PATH", "deployed/shop's")
            .status()
            .unwrap()
            .success()
    );
    let args = std::fs::read_to_string(calls).unwrap();
    assert!(args.lines().any(|arg| arg == "--baseline"));
    assert!(args.lines().any(|arg| arg == "deployed/shop's"));
    assert!(args.lines().any(|arg| arg == "--focused"));
}

#[cfg(unix)]
#[test]
fn visual_docs_external_pages_contract_and_preview_fallback_are_wired() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let reusable =
        std::fs::read_to_string(root.join(".github/workflows/visual-docs-reusable.yml")).unwrap();
    let action = std::fs::read_to_string(root.join("visual-docs/action.yml")).unwrap();
    let aggregate = std::fs::read_to_string(root.join("visual-docs-aggregate/action.yml")).unwrap();
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();

    for contract in [
        "\n  pages-repository:",
        "\n  pages-token:",
        "external_repository: ${{ inputs.pages-repository }}",
        "personal_token: ${{ inputs.pages-token }}",
        "args+=(--baseline \"$BASELINE_PATH\" --focused)",
        "repo: ${{ inputs.pages-repository || github.repository }}",
    ] {
        assert!(
            action.contains(contract)
                || reusable.contains(contract)
                || aggregate.contains(contract)
                || readme.contains(contract),
            "{contract}"
        );
    }
    assert!(
        reusable.contains("pages-repository: ${{ inputs.pages-repository }}")
            && reusable.contains("pages-token: ${{ secrets.pages-token }}"),
        "reusable workflow must forward external Pages credentials"
    );
    assert!(
        aggregate.contains("pages_repo=\"${OWNER}/${REPO_NAME}\"")
            && aggregate
                .contains("main_url=\"https://${pages_repo%%/*}.github.io/${pages_repo#*/}\"")
            && aggregate.contains("pages-repository must be an owner/name"),
        "aggregated comments must validate and derive the same external Pages host"
    );
    assert!(
        readme.contains("pages-repository: your-org/visual-docs-pages")
            && readme.contains("pages-token: ${{ secrets.VISUAL_DOCS_PAGES_TOKEN }}")
            && readme.contains("must be public"),
        "external Pages documentation must stay aligned with the action contract"
    );

    let config_step = action.find("    - name: Resolve config").unwrap();
    let config_run = action[config_step..].find("      run: |\n").unwrap()
        + config_step
        + "      run: |\n".len();
    let config_end = action[config_run..]
        .find("\n    - name:")
        .map(|offset| config_run + offset)
        .unwrap();
    let config_script = action[config_run..config_end]
        .lines()
        .map(|line| line.strip_prefix("        ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("${{ github.repository }}", "source/app")
        .replace("${{ github.repository_owner }}", "source")
        .replace("${{ github.event.repository.name }}", "app")
        .replace("${{ github.event.pull_request.number }}", "17");
    let dir = TempDir::new().unwrap();
    let output = dir.path().join("output");
    let base_env = |command: &mut std::process::Command| {
        command
            .env("INPUT_ARCH", "arm64")
            .env("INPUT_PROJECT", "web")
            .env("INPUT_MANIFEST", "")
            .env("INPUT_GALLERY_URL", "")
            .env("INPUT_BASELINE_URL", "")
            .env("INPUT_PAGES", "true")
            .env("INPUT_PUBLISH", "true")
            .env("GITHUB_OUTPUT", &output);
    };

    let mut missing = command("bash");
    missing.arg("-c").arg(&config_script);
    base_env(&mut missing);
    let failure = missing
        .env("INPUT_PAGES_REPOSITORY", "docs/galleries")
        .env("INPUT_PAGES_TOKEN", "")
        .output()
        .unwrap();
    assert!(!failure.status.success());
    assert!(
        String::from_utf8_lossy(&failure.stderr).contains("pages-token is required"),
        "{}",
        String::from_utf8_lossy(&failure.stderr)
    );
    let mut invalid = command("bash");
    invalid.arg("-c").arg(&config_script);
    base_env(&mut invalid);
    let failure = invalid
        .env("INPUT_PAGES_REPOSITORY", "not-a-repository")
        .env("INPUT_PAGES_TOKEN", "token")
        .output()
        .unwrap();
    assert!(!failure.status.success());
    assert!(
        String::from_utf8_lossy(&failure.stderr).contains("pages-repository must be an owner/name")
    );

    let mut external = command("bash");
    external.arg("-c").arg(&config_script);
    base_env(&mut external);
    let success = external
        .env("INPUT_PAGES_REPOSITORY", "docs/galleries")
        .env("INPUT_PAGES_TOKEN", "token")
        .output()
        .unwrap();
    assert!(
        success.status.success(),
        "{}",
        String::from_utf8_lossy(&success.stderr)
    );
    let outputs = std::fs::read_to_string(&output).unwrap();
    assert!(
        outputs.contains("gallery_url=https://docs.github.io/galleries/pr-17/web/arm64"),
        "{outputs}"
    );
    assert!(
        outputs.contains("baseline_url=https://docs.github.io/galleries/web/arm64"),
        "{outputs}"
    );

    // Execute the action's canonical-baseline fetch against a real local
    // gh-pages branch. Only the remote URL is replaced; sparse checkout,
    // branch fetch, index detection, and output resolution are the shipped shell.
    let remote = dir.path().join("pages");
    std::fs::create_dir_all(remote.join("web/arm64")).unwrap();
    std::fs::write(
        remote.join("web/arm64/captures.json"),
        r#"{"schema":1,"shots":[]}"#,
    )
    .unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.name", "Test"],
        vec!["config", "user.email", "test@example.com"],
        vec!["add", "."],
        vec!["commit", "-qm", "gallery"],
        vec!["branch", "-M", "gh-pages"],
    ] {
        assert!(
            command("git")
                .args(args)
                .current_dir(&remote)
                .status()
                .unwrap()
                .success()
        );
    }
    let fetch_step = action
        .find("    - name: Fetch canonical gallery baseline")
        .unwrap();
    let fetch_run =
        action[fetch_step..].find("      run: |\n").unwrap() + fetch_step + "      run: |\n".len();
    let fetch_end = action[fetch_run..]
        .find("\n    - name:")
        .map(|offset| fetch_run + offset)
        .unwrap();
    let fetch_script = action[fetch_run..fetch_end]
        .lines()
        .map(|line| line.strip_prefix("        ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n")
        .replace(
            "\"https://github.com/${PAGES_REPO}.git\"",
            &format!("\"{}\"", remote.display()),
        );
    let fetch_output = dir.path().join("fetch-output");
    let fetch = command("bash")
        .arg("-c")
        .arg(&fetch_script)
        .env("PAGES_REPO", "docs/galleries")
        .env("PAGES_TOKEN", "token")
        .env("DEST", "web/arm64")
        .env("ARCH", "arm64")
        .env("RUNNER_TEMP", dir.path())
        .env("GITHUB_OUTPUT", &fetch_output)
        .output()
        .unwrap();
    assert!(
        fetch.status.success(),
        "{}",
        String::from_utf8_lossy(&fetch.stderr)
    );
    let fetch_outputs = std::fs::read_to_string(&fetch_output).unwrap();
    assert!(fetch_outputs.contains("found=true"), "{fetch_outputs}");
    let baseline_root = fetch_outputs
        .lines()
        .find_map(|line| line.strip_prefix("path="))
        .unwrap();
    assert!(
        Path::new(baseline_root)
            .join("arm64/captures.json")
            .is_file(),
        "{fetch_outputs}"
    );

    let missing_output = dir.path().join("missing-output");
    let missing_index = command("bash")
        .arg("-c")
        .arg(&fetch_script)
        .env("PAGES_REPO", "docs/galleries")
        .env("PAGES_TOKEN", "token")
        .env("DEST", "missing/arm64")
        .env("ARCH", "arm64")
        .env("RUNNER_TEMP", dir.path())
        .env("GITHUB_OUTPUT", &missing_output)
        .output()
        .unwrap();
    assert!(missing_index.status.success());
    assert_eq!(
        std::fs::read_to_string(&missing_output).unwrap(),
        "found=false\n"
    );
    assert!(
        String::from_utf8_lossy(&missing_index.stdout)
            .contains("no canonical gallery at missing/arm64")
    );

    let no_branch = dir.path().join("pages-without-gh-pages");
    std::fs::create_dir_all(&no_branch).unwrap();
    std::fs::write(no_branch.join("README"), "seed").unwrap();
    for args in [
        vec!["init", "-q"],
        vec!["config", "user.name", "Test"],
        vec!["config", "user.email", "test@example.com"],
        vec!["add", "."],
        vec!["commit", "-qm", "seed"],
    ] {
        assert!(
            command("git")
                .args(args)
                .current_dir(&no_branch)
                .status()
                .unwrap()
                .success()
        );
    }
    let no_branch_script = fetch_script.replace(
        &remote.display().to_string(),
        &no_branch.display().to_string(),
    );
    let no_branch_output = dir.path().join("no-branch-output");
    let branch_absent = command("bash")
        .arg("-c")
        .arg(no_branch_script)
        .env("PAGES_REPO", "docs/galleries")
        .env("PAGES_TOKEN", "token")
        .env("DEST", "web/arm64")
        .env("ARCH", "arm64")
        .env("RUNNER_TEMP", dir.path())
        .env("GITHUB_OUTPUT", &no_branch_output)
        .output()
        .unwrap();
    assert!(branch_absent.status.success());
    assert_eq!(
        std::fs::read_to_string(&no_branch_output).unwrap(),
        "found=false\n"
    );
    assert!(
        String::from_utf8_lossy(&branch_absent.stdout).contains("no canonical gallery branch yet")
    );

    // One first-job preflight gates matrix resolution and every side-effecting
    // path, including event-only maintenance jobs.
    for dependency in [
        "arches:\n    needs: pages-preflight",
        "needs: [pages-preflight, arches]",
        "needs: [pages-preflight, arches, capture]",
        "cleanup-preview:\n    needs: pages-preflight",
        "prune-history:\n    needs: pages-preflight",
    ] {
        assert!(reusable.contains(dependency), "{dependency}");
    }
    let validation_marker = "      - name: Validate external Pages configuration";
    assert_eq!(reusable.matches(validation_marker).count(), 1);
    let block = &reusable[reusable.find(validation_marker).unwrap()..];
    let run_start = block.find("        run: |\n").unwrap() + "        run: |\n".len();
    let run_end = block[run_start..].find("\n\n  #").unwrap() + run_start;
    let script = block[run_start..run_end]
        .lines()
        .map(|line| line.strip_prefix("          ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n");
    for (repo, token, succeeds) in [
        ("", "", true),
        ("docs/galleries", "token", true),
        ("docs/galleries", "", false),
        ("invalid", "token", false),
    ] {
        let result = command("bash")
            .arg("-c")
            .arg(&script)
            .env("PAGES_REPOSITORY", repo)
            .env("PAGES_TOKEN", token)
            .output()
            .unwrap();
        assert_eq!(
            result.status.success(),
            succeeds,
            "repo={repo:?}, stderr={}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    let aggregate_step = aggregate
        .find("    - name: Render and upsert the aggregated comment")
        .unwrap();
    let aggregate_run = aggregate[aggregate_step..].find("      run: |\n").unwrap()
        + aggregate_step
        + "      run: |\n".len();
    let aggregate_end = aggregate[aggregate_run..]
        .find("\n    - name:")
        .map_or(aggregate.len(), |offset| aggregate_run + offset);
    let aggregate_script = aggregate[aggregate_run..aggregate_end]
        .lines()
        .map(|line| line.strip_prefix("        ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n");
    let invalid_aggregate = command("bash")
        .arg("-c")
        .arg(aggregate_script)
        .env("COMMENT_BASE_REF", "")
        .env("BASE_REF_DEFAULT", "")
        .env("PAGES_REPOSITORY", "invalid")
        .output()
        .unwrap();
    assert!(!invalid_aggregate.status.success());
    assert!(
        String::from_utf8_lossy(&invalid_aggregate.stderr)
            .contains("pages-repository must be an owner/name")
    );

    let justfile = std::fs::read_to_string(root.join("justfile")).unwrap();
    assert!(
        justfile.contains("\nalias gate := check\n"),
        "`just gate` must remain an alias of the full check gate"
    );
}

#[test]
fn aggregated_comment_mode_is_wired_end_to_end() {
    // The aggregated surface spans three files that must stay in lockstep: the
    // reusable workflow exposes `comment-mode` and forwards it, the per-project
    // action suppresses its own comment in that mode, and the `visual-docs-aggregate`
    // action composes `screencomp comment --projects` into one upserted comment.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let reusable =
        std::fs::read_to_string(root.join(".github/workflows/visual-docs-reusable.yml")).unwrap();
    let action = std::fs::read_to_string(root.join("visual-docs/action.yml")).unwrap();
    let aggregate = std::fs::read_to_string(root.join("visual-docs-aggregate/action.yml")).unwrap();

    // Reusable workflow: the mode is a real input, forwarded to the per-project
    // action, and there is an aggregate-comment job composing the aggregate action.
    assert!(
        reusable.contains("\n      comment-mode:"),
        "reusable workflow missing comment-mode input"
    );
    assert!(
        reusable.contains("comment-mode: ${{ inputs.comment-mode }}"),
        "report job must forward comment-mode to the per-project action"
    );
    assert!(
        reusable.contains("aggregate-comment:")
            && reusable.contains("inputs.comment-mode == 'aggregated'")
            && reusable.contains("uses: nickderobertis/screencomp/visual-docs-aggregate@v0"),
        "aggregate-comment job must gate on the mode and compose the aggregate action"
    );
    // The aggregate job hands the resolved matrix to the action.
    assert!(
        reusable.contains("matrix: ${{ toJSON(fromJSON(needs.arches.outputs.matrix).include) }}"),
        "aggregate-comment must pass the resolved capture matrix"
    );

    // Per-project action: a comment-mode input whose 'aggregated' value suppresses
    // this lane's own comment (so it isn't double-posted alongside the combined one).
    assert!(
        action.contains("comment-mode:"),
        "per-project action missing comment-mode input"
    );
    assert!(
        action.contains("inputs.comment-mode != 'aggregated'"),
        "per-project comment steps must be suppressed in aggregated mode"
    );

    // Aggregate action: builds a schema-2 projects spec and renders it with a
    // single stable aggregate marker, upserting by that marker.
    assert!(
        aggregate.contains("screencomp comment --projects")
            && aggregate.contains("{schema: 2, projects: $projects}")
            && aggregate.contains("baseline_url: $baseline_url")
            && aggregate.contains("current_url: $current_url")
            && aggregate.contains("marker=\"screencomp-aggregate\""),
        "aggregate action must compose `comment --projects` under a stable marker"
    );
}

/// Recursively copy `src` into `dst` (creating `dst`), using only path APIs so
/// the artifact round-trip behaves identically on Windows and Unix.
// Only used by the Unix-scoped reusable-workflow lanes test above.
#[cfg(unix)]
fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let target = dst.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

#[cfg(unix)]
#[test]
fn shipped_pr_preview_shell_builds_focused_diff_and_recovers_without_canonical() {
    let dir = TempDir::new().unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let action = std::fs::read_to_string(root.join("visual-docs/action.yml")).unwrap();
    let binary = PathBuf::from(env!("CARGO_BIN_EXE_screencomp"));
    let binary_dir = binary.parent().unwrap();
    let path = std::env::join_paths(std::iter::once(binary_dir.to_path_buf()).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
    ))
    .unwrap();

    let canonical = dir.path().join("canonical-repository");
    std::fs::create_dir_all(&canonical).unwrap();
    assert!(
        command(&binary)
            .args(["gallery", "--input"])
            .arg(baseline())
            .arg("--output")
            .arg(&canonical)
            .status()
            .unwrap()
            .success()
    );
    for args in [
        ["init", "-q"].as_slice(),
        ["config", "user.name", "Test"].as_slice(),
        ["config", "user.email", "test@example.com"].as_slice(),
        ["add", "."].as_slice(),
        ["commit", "-qm", "canonical"].as_slice(),
        ["branch", "-M", "gh-pages"].as_slice(),
    ] {
        assert!(
            command("git")
                .args(args)
                .current_dir(&canonical)
                .status()
                .unwrap()
                .success()
        );
    }

    let fetch_step = action
        .find("    - name: Fetch canonical gallery baseline")
        .unwrap();
    let fetch_run =
        action[fetch_step..].find("      run: |\n").unwrap() + fetch_step + "      run: |\n".len();
    let fetch_end = action[fetch_run..].find("\n    - name:").unwrap() + fetch_run;
    let fetch_script = action[fetch_run..fetch_end]
        .lines()
        .map(|line| line.strip_prefix("        ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n")
        .replace(
            "\"https://github.com/${PAGES_REPO}.git\"",
            &format!("\"{}\"", canonical.display()),
        );
    let build_step = action.find("    - name: Build gallery").unwrap();
    let build_run =
        action[build_step..].find("      run: |\n").unwrap() + build_step + "      run: |\n".len();
    let build_end = action[build_run..].find("\n    - name:").unwrap() + build_run;
    let build_script = action[build_run..build_end]
        .lines()
        .map(|line| line.strip_prefix("        ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n");

    let preview_work = dir.path().join("preview-work");
    std::fs::create_dir_all(&preview_work).unwrap();
    let fetch_output = preview_work.join("fetch-output");
    let fetched = command("bash")
        .arg("-c")
        .arg(&fetch_script)
        .current_dir(&preview_work)
        .env("PAGES_REPO", "docs/galleries")
        .env("PAGES_TOKEN", "token")
        .env("DEST", "")
        .env("ARCH", "")
        .env("RUNNER_TEMP", dir.path())
        .env("GITHUB_OUTPUT", &fetch_output)
        .output()
        .unwrap();
    assert!(
        fetched.status.success(),
        "{}",
        String::from_utf8_lossy(&fetched.stderr)
    );
    let fetch_outputs = std::fs::read_to_string(&fetch_output).unwrap();
    let baseline_path = fetch_outputs
        .lines()
        .find_map(|line| line.strip_prefix("path="))
        .unwrap();
    let built = command("bash")
        .arg("-c")
        .arg(&build_script)
        .current_dir(&preview_work)
        .env("PATH", &path)
        .env("CURRENT", current())
        .env("ARCH", "")
        .env("GALLERY_TITLE", "PR preview")
        .env("BASELINE_FOUND", "true")
        .env("BASELINE_PATH", baseline_path)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let site = preview_work.join("site");
    let html = std::fs::read_to_string(site.join("index.html")).unwrap();
    assert!(html.contains("<h2>Changed</h2>"), "{html}");
    assert!(html.contains("<summary>Unchanged ("), "{html}");
    assert!(!html.contains("<h2>Unchanged</h2>"), "{html}");
    for file in [
        "baseline/captures.json",
        "current/captures.json",
        "baseline/about-desktop.png",
        "current/about-desktop.png",
    ] {
        assert!(site.join(file).is_file(), "{file}");
    }

    let no_canonical = dir.path().join("repository-without-gh-pages");
    std::fs::create_dir_all(&no_canonical).unwrap();
    std::fs::write(no_canonical.join("README"), "seed").unwrap();
    for args in [
        ["init", "-q"].as_slice(),
        ["config", "user.name", "Test"].as_slice(),
        ["config", "user.email", "test@example.com"].as_slice(),
        ["add", "."].as_slice(),
        ["commit", "-qm", "seed"].as_slice(),
    ] {
        assert!(
            command("git")
                .args(args)
                .current_dir(&no_canonical)
                .status()
                .unwrap()
                .success()
        );
    }
    let recovery_fetch = fetch_script.replace(
        &canonical.display().to_string(),
        &no_canonical.display().to_string(),
    );
    let recovery_work = dir.path().join("recovery-work");
    std::fs::create_dir_all(&recovery_work).unwrap();
    let recovery_output = recovery_work.join("fetch-output");
    assert!(
        command("bash")
            .arg("-c")
            .arg(recovery_fetch)
            .current_dir(&recovery_work)
            .env("PAGES_REPO", "docs/galleries")
            .env("PAGES_TOKEN", "token")
            .env("DEST", "")
            .env("ARCH", "")
            .env("RUNNER_TEMP", dir.path())
            .env("GITHUB_OUTPUT", &recovery_output)
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(
        std::fs::read_to_string(&recovery_output).unwrap(),
        "found=false\n"
    );
    assert!(
        command("bash")
            .arg("-c")
            .arg(&build_script)
            .current_dir(&recovery_work)
            .env("PATH", &path)
            .env("CURRENT", current())
            .env("ARCH", "")
            .env("GALLERY_TITLE", "First preview")
            .env("BASELINE_FOUND", "false")
            .env("BASELINE_PATH", "")
            .status()
            .unwrap()
            .success()
    );
    let recovery_site = recovery_work.join("site");
    let recovery_html = std::fs::read_to_string(recovery_site.join("index.html")).unwrap();
    assert!(!recovery_html.contains("<h2>Changed</h2>"));
    assert!(recovery_site.join("captures.json").is_file());
    assert!(recovery_site.join("about-desktop.png").is_file());
    assert!(!recovery_site.join("baseline").exists());
}

/// Extract one composite-action step's `run:` as a runnable bash script,
/// undenting it and substituting the `github.*` expressions the runner would
/// have expanded. The shipped shell is then executed verbatim. Both a `run: |`
/// block and a one-line `run:` are supported.
#[cfg(unix)]
fn action_step_script(action: &str, step_name: &str) -> String {
    let start = action
        .find(&format!("    - name: {step_name}\n"))
        .unwrap_or_else(|| panic!("no step named {step_name}"));
    // Bound the slice to this step first: a step whose `run:` is a single line
    // would otherwise pick up a later step's block.
    let step = &action[start..];
    let step = step
        .split_once("\n    - name:")
        .map_or(step, |(head, _)| head);
    let body = match step.split_once("      run: |\n") {
        Some((_, block)) => block
            .lines()
            .map(|line| line.strip_prefix("        ").unwrap_or(line))
            .collect::<Vec<_>>()
            .join("\n"),
        None => step
            .split_once("      run: ")
            .unwrap_or_else(|| panic!("step {step_name} has no run:"))
            .1
            .lines()
            .next()
            .unwrap_or_default()
            .to_string(),
    };
    body.replace("${{ github.repository }}", "source/app")
        .replace("${{ github.repository_owner }}", "source")
        .replace("${{ github.event.repository.name }}", "app")
        .replace("${{ github.event.pull_request.number }}", "17")
}

/// Run the `visual-docs` action's "Resolve config" step for one project/arch lane
/// and return its `$GITHUB_OUTPUT` key/value lines.
#[cfg(unix)]
fn resolve_lane_config(action: &str, dir: &Path, lane: &str, project: &str, arch: &str) -> String {
    let output = dir.join(format!("cfg-{lane}"));
    let result = command("bash")
        .arg("-c")
        .arg(action_step_script(action, "Resolve config"))
        .env("INPUT_ARCH", arch)
        .env("INPUT_PROJECT", project)
        .env("INPUT_MANIFEST", "")
        .env("INPUT_GALLERY_URL", "")
        .env("INPUT_BASELINE_URL", "")
        .env("INPUT_PAGES", "true")
        .env("INPUT_PUBLISH", "true")
        .env("INPUT_PAGES_REPOSITORY", "")
        .env("INPUT_PAGES_TOKEN", "")
        .env("GITHUB_OUTPUT", &output)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    std::fs::read_to_string(&output).unwrap()
}

#[cfg(unix)]
fn output_value(outputs: &str, key: &str) -> String {
    outputs
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .unwrap_or_default()
        .to_string()
}

/// Every report lane hands its gallery off staged under the exact subpath it
/// would otherwise have pushed to, so merging the artifacts reconstructs the tree
/// N per-lane pushes produced — the property that lets ONE commit replace N and
/// take the superseded-Pages-build race with it.
#[cfg(unix)]
#[test]
fn coalesced_pages_deploy_merges_every_lane_into_one_publishable_tree() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let action = std::fs::read_to_string(root.join("visual-docs/action.yml")).unwrap();
    let stage = action_step_script(&action, "Stage the gallery for a coalesced deploy");
    let dir = TempDir::new().unwrap();

    // Two projects on one arch, plus the project-level layout that deploys to the
    // branch root — the three destination shapes the action can produce.
    let lanes = [
        ("web", "web", "arm64"),
        ("shop", "shop", "arm64"),
        ("plain", "", ""),
    ];
    let merged = dir.path().join("merged");
    std::fs::create_dir_all(&merged).unwrap();

    for event in ["pull_request", "push"] {
        for (lane, project, arch) in lanes {
            let work = dir.path().join(format!("{event}-{lane}"));
            std::fs::create_dir_all(work.join("site/img")).unwrap();
            std::fs::write(work.join("site/index.html"), format!("gallery {lane}")).unwrap();
            std::fs::write(work.join("site/img/home.png"), b"png").unwrap();

            let outputs = resolve_lane_config(&action, dir.path(), lane, project, arch);
            let staged = command("bash")
                .arg("-c")
                .arg(&stage)
                .env("DEST", output_value(&outputs, "dest"))
                .env("SUBPATH", output_value(&outputs, "subpath"))
                .env("EVENT_NAME", event)
                .env("PR_NUMBER", "17")
                .current_dir(&work)
                .output()
                .unwrap();
            assert!(
                staged.status.success(),
                "{}",
                String::from_utf8_lossy(&staged.stderr)
            );

            // `actions/download-artifact` with merge-multiple unpacks every lane's
            // upload into one directory; copying them over each other is that.
            let unpack = command("bash")
                .arg("-c")
                .arg(format!(
                    "cp -R {}/. {}/",
                    work.join("pages-upload").display(),
                    merged.display()
                ))
                .output()
                .unwrap();
            assert!(unpack.status.success());
        }
    }

    // The PR event nests every lane under this PR's preview prefix; the push event
    // publishes the canonical paths. Both land in the same tree, so one root push
    // with keep_files deploys exactly what the per-lane pushes would have.
    for path in [
        "pr-17/web/arm64/index.html",
        "pr-17/web/arm64/img/home.png",
        "pr-17/shop/arm64/index.html",
        "pr-17/index.html",
        "web/arm64/index.html",
        "shop/arm64/index.html",
        "index.html",
    ] {
        assert!(merged.join(path).is_file(), "missing {path}");
    }
    assert_eq!(
        std::fs::read_to_string(merged.join("pr-17/shop/arm64/index.html")).unwrap(),
        "gallery shop",
        "each lane's gallery must survive the merge intact"
    );
}

/// Write a stub `gh` that replaces only the GitHub API boundary: it answers each
/// `--jq` selector from a scripted list of "<build-id> <status>" polls and
/// records rebuild requests, so the shipped script's decisions — real bash, real
/// script — are the only thing under test. `$WORK` must point at `work`.
///
/// A `"<rebuild>"` entry splits the list: polls after it are only served once a
/// rebuild was accepted or a real push reached the remote (`post-receive` in
/// `write_gallery_remote`), as GitHub only starts that build then.
#[cfg(unix)]
fn write_gh_stub(work: &Path, polls: &[&str]) -> PathBuf {
    std::fs::create_dir_all(work).unwrap();
    let stub = work.join("gh");
    std::fs::write(
        &stub,
        r#"#!/usr/bin/env bash
set -uo pipefail
filter=""; method=""; path=""; prev=""
for arg in "$@"; do
  case "$prev" in --jq) filter="$arg" ;; --method) method="$arg" ;; esac
  case "$arg" in repos/*) path="$arg" ;; esac
  prev="$arg"
done
start_triggered_build() { "$WORK/start-triggered-build"; }
case "$method $path" in
  "POST "*/pages/builds)
    echo rebuild >>"$WORK/posts"
    [ ! -f "$WORK/deny-rebuild" ] || { echo 'gh: Resource not accessible by integration (HTTP 403)' >&2; exit 1; }
    start_triggered_build
    exit 0
    ;;
  " "*/pages)
    [ "$filter" = .source.branch ] || exit 1
    [ ! -f "$WORK/deny-pages-source" ] || { echo 'gh: Not Found (HTTP 404)' >&2; exit 1; }
    if [ -f "$WORK/pages-branch" ]; then cat "$WORK/pages-branch"; else echo gallery-branch; fi
    exit 0
    ;;
esac
seen=$(cat "$WORK/cursor" 2>/dev/null || echo 0)
poll=$(sed -n "$((seen + 1))p" "$WORK/polls")
[ -n "$poll" ] || poll=$(tail -1 "$WORK/polls")
[ "$poll" != unreadable ] || exit 1
case "$filter" in
  # `.url` and `.status` are read as one logical poll; only the second advances.
  .url) printf 'https://api.github.com/repos/o/r/pages/builds/%s\n' "${poll%% *}" ;;
  .status) echo $((seen + 1)) >"$WORK/cursor"; printf '%s\n' "${poll##* }" ;;
  *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(
        &stub,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .unwrap();
    let (before, after) = match polls.iter().position(|poll| *poll == "<rebuild>") {
        Some(split) => (&polls[..split], Some(&polls[split + 1..])),
        None => (polls, None),
    };
    let starter = work.join("start-triggered-build");
    std::fs::write(
        &starter,
        format!(
            "#!/usr/bin/env bash\nW={w}\n[ ! -f \"$W/polls-after\" ] || {{ mv \"$W/polls-after\" \"$W/polls\"; rm -f \"$W/cursor\"; }}\n",
            w = shell_quote(work.display())
        ),
    )
    .unwrap();
    std::fs::set_permissions(
        &starter,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .unwrap();
    std::fs::write(work.join("polls"), format!("{}\n", before.join("\n"))).unwrap();
    if let Some(after) = after {
        std::fs::write(work.join("polls-after"), format!("{}\n", after.join("\n"))).unwrap();
    }
    stub
}

/// Count the rebuild requests the stub recorded for one work directory.
#[cfg(unix)]
fn gh_stub_rebuilds(work: &Path) -> usize {
    std::fs::read_to_string(work.join("posts"))
        .map(|log| log.lines().count())
        .unwrap_or(0)
}

/// Run one subcommand of the shipped Pages build gate against that stub.
#[cfg(unix)]
fn run_pages_build_gate(
    dir: &Path,
    label: &str,
    polls: &[&str],
    previous_build: &str,
    subcommand: &str,
) -> (std::process::Output, usize) {
    run_pages_build_gate_with_env(dir, label, polls, previous_build, subcommand, &[])
}

/// [`run_pages_build_gate`] with extra environment, applied last so it can
/// override the defaults.
#[cfg(unix)]
fn run_pages_build_gate_with_env(
    dir: &Path,
    label: &str,
    polls: &[&str],
    previous_build: &str,
    subcommand: &str,
    extra_env: &[(&str, String)],
) -> (std::process::Output, usize) {
    let work = dir.join(label);
    let stub = write_gh_stub(&work, polls);
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/visual-docs-pages-build.sh");
    let output = command("bash")
        .arg(&script)
        .arg(subcommand)
        .env("WORK", &work)
        .env("GH_BIN", &stub)
        .env("REPO", "o/r")
        .env("GH_TOKEN", "token")
        // Real git, redirected to a local bare remote (absent unless a test made
        // one, so a push there fails as a refused one would, and never goes online).
        .env("GIT_CONFIG_COUNT", "1")
        .env(
            "GIT_CONFIG_KEY_0",
            format!("url.file://{}.insteadOf", work.join("remote.git").display()),
        )
        .env(
            "GIT_CONFIG_VALUE_0",
            "https://x-access-token:token@github.com/o/r.git",
        )
        .env("PREVIOUS_BUILD", previous_build)
        .env("POLL_SECONDS", "0")
        .env("APPEAR_ATTEMPTS", "3")
        .env("SETTLE_ATTEMPTS", "3")
        .envs(extra_env.iter().map(|(key, value)| (*key, value.as_str())))
        .output()
        .unwrap();
    let posts = gh_stub_rebuilds(&work);
    (output, posts)
}

/// A multi-project run must not finish green with the gallery unpublished. The
/// gate passes only once the build the deploy triggered reaches `built`, retries
/// a superseded one exactly once (the failure mode this change exists for), and
/// fails loudly when it still errors.
#[cfg(unix)]
#[test]
fn pages_build_gate_passes_on_a_built_build_and_fails_on_an_errored_one() {
    let dir = TempDir::new().unwrap();

    // `record` names the build already published, so the gate can tell the one
    // the deploy triggers apart from it.
    let (recorded, _) = run_pages_build_gate(dir.path(), "record", &["100 built"], "", "record");
    assert!(recorded.status.success());
    assert_eq!(String::from_utf8_lossy(&recorded.stdout).trim(), "100");

    // Happy path: a new build appears, finishes, and the run proceeds.
    let (ok, posts) = run_pages_build_gate(
        dir.path(),
        "built",
        &["101 building", "101 built"],
        "100",
        "verify",
    );
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    assert!(String::from_utf8_lossy(&ok.stdout).contains("pages build succeeded"));
    assert_eq!(posts, 0, "a healthy build needs no rebuild");

    // Superseded by an external writer: `errored` with the same commit, which
    // rebuilds cleanly. Recovered, not failed — and rebuilt exactly once.
    let (recovered, posts) = run_pages_build_gate(
        dir.path(),
        "superseded",
        &["101 errored", "<rebuild>", "102 building", "102 built"],
        "100",
        "verify",
    );
    assert!(
        recovered.status.success(),
        "{}",
        String::from_utf8_lossy(&recovered.stderr)
    );
    assert!(
        String::from_utf8_lossy(&recovered.stdout).contains("succeeded for o/r after a rebuild")
    );
    assert_eq!(posts, 1);

    // Genuinely broken: still errored after the rebuild, so the run goes red
    // instead of leaving the site errored and the gallery stale.
    let (failed, posts) = run_pages_build_gate(
        dir.path(),
        "errored",
        &["101 errored", "<rebuild>", "102 errored"],
        "100",
        "verify",
    );
    assert!(
        !failed.status.success(),
        "an errored build must fail the run"
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(
        stderr.contains("::error::") && stderr.contains("the published gallery is stale"),
        "{stderr}"
    );
    assert_eq!(posts, 1);

    // A token without pages:read cannot observe the build. The coalesced deploy
    // still happened, so warn rather than failing every run of a caller that
    // never granted the permission.
    let (unreadable, posts) =
        run_pages_build_gate(dir.path(), "unreadable", &["unreadable"], "", "verify");
    assert!(
        unreadable.status.success(),
        "{}",
        String::from_utf8_lossy(&unreadable.stderr)
    );
    assert!(
        String::from_utf8_lossy(&unreadable.stderr).contains("::warning::"),
        "{}",
        String::from_utf8_lossy(&unreadable.stderr)
    );
    assert_eq!(posts, 0);

    // Pages is readable but the branch drives no build (an Actions-sourced site,
    // say), so the deploy simply goes unverified. Warn with the setting to change.
    let (absent, posts) =
        run_pages_build_gate(dir.path(), "absent", &["100 built"], "100", "verify");
    assert!(
        absent.status.success(),
        "{}",
        String::from_utf8_lossy(&absent.stderr)
    );
    assert!(
        String::from_utf8_lossy(&absent.stderr).contains("Deploy from a branch"),
        "{}",
        String::from_utf8_lossy(&absent.stderr)
    );
    assert_eq!(posts, 0);

    // A build that never settles leaves the gallery stale just as surely as one
    // that errors, so it fails rather than timing out into a green run.
    let (stuck, _) = run_pages_build_gate(dir.path(), "stuck", &["101 building"], "100", "verify");
    assert!(!stuck.status.success());
    assert!(
        String::from_utf8_lossy(&stuck.stderr).contains("still running after 3 polls"),
        "{}",
        String::from_utf8_lossy(&stuck.stderr)
    );

    // Recovering from a supersede needs pages:write. When the rebuild is refused
    // the gate cannot recover, so it fails and names the missing permission.
    std::fs::create_dir_all(dir.path().join("denied")).unwrap();
    std::fs::write(dir.path().join("denied/deny-rebuild"), "").unwrap();
    let (denied, posts) = run_pages_build_gate(
        dir.path(),
        "denied",
        &["101 errored", "101 errored"],
        "100",
        "verify",
    );
    assert!(!denied.status.success());
    assert!(
        String::from_utf8_lossy(&denied.stderr).contains("pages:write"),
        "{}",
        String::from_utf8_lossy(&denied.stderr)
    );
    assert_eq!(posts, 1);

    // A typo in the composing action must not look like a healthy deploy.
    let (unknown, _) = run_pages_build_gate(dir.path(), "unknown", &["100 built"], "", "publish");
    assert!(!unknown.status.success());
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("want record|verify"),
        "{}",
        String::from_utf8_lossy(&unknown.stderr)
    );

    // The repository and the poll budget reach the API path, arithmetic, and
    // `sleep`, so a malformed one is rejected up front instead of hanging or
    // producing a nonsense request.
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/visual-docs-pages-build.sh");
    for (repo, attempts, expected) in [
        ("not-a-repository", "3", "REPO must be an owner/name"),
        ("o/r", "many", "APPEAR_ATTEMPTS must be a non-negative"),
    ] {
        let rejected = command("bash")
            .arg(&script)
            .arg("verify")
            .env("REPO", repo)
            .env("APPEAR_ATTEMPTS", attempts)
            .output()
            .unwrap();
        assert!(!rejected.status.success(), "{repo} {attempts}");
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains(expected),
            "{}",
            String::from_utf8_lossy(&rejected.stderr)
        );
    }
}

/// Render `value` as one single-quoted shell word: these generated scripts embed
/// `TMPDIR`-derived paths, which may hold spaces or shell metacharacters.
#[cfg(unix)]
fn shell_quote(value: impl std::fmt::Display) -> String {
    format!("'{}'", value.to_string().replace('\'', r"'\''"))
}

#[cfg(unix)]
fn remote_git(remote: &Path, args: &[&str]) -> String {
    let output = command("git")
        .arg("-C")
        .arg(remote)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Create the bare gallery remote: `gallery-branch` with one commit, whose
/// `post-receive` starts the scripted build and logs the push. Returns its head.
#[cfg(unix)]
fn write_gallery_remote(work: &Path) -> String {
    let remote = work.join("remote.git");
    let seed = work.join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    std::fs::write(seed.join("index.html"), "gallery").unwrap();
    assert!(
        command("git")
            .args(["init", "-q", "--bare", remote.to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );
    for args in [
        vec!["init", "-q", "-b", "gallery-branch"],
        vec!["add", "."],
        vec![
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@e",
            "commit",
            "-qm",
            "deploy",
        ],
        vec!["push", "-q", remote.to_str().unwrap(), "gallery-branch"],
    ] {
        assert!(
            command("git")
                .args(&args)
                .current_dir(&seed)
                .status()
                .unwrap()
                .success()
        );
    }
    let hook = remote.join("hooks/post-receive");
    std::fs::write(
        &hook,
        format!(
            "#!/usr/bin/env bash\nW={w}\ncat >>\"$W/pushes\"\n\"$W/start-triggered-build\"\n",
            w = shell_quote(work.display())
        ),
    )
    .unwrap();
    std::fs::set_permissions(
        &hook,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .unwrap();
    remote_git(&remote, &["rev-parse", "refs/heads/gallery-branch"])
}

#[cfg(unix)]
fn gh_stub_pushes(work: &Path) -> usize {
    std::fs::read_to_string(work.join("pushes"))
        .map(|log| log.lines().count())
        .unwrap_or(0)
}

/// Run `verify` with a token holding only `pages: read` and contents access:
/// `POST pages/builds` is refused and the gallery branch can be pushed.
#[cfg(unix)]
fn run_read_only_pages_gate(dir: &Path, label: &str, polls: &[&str]) -> std::process::Output {
    let work = dir.join(label);
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("deny-rebuild"), "").unwrap();
    write_gallery_remote(&work);
    run_pages_build_gate(dir, label, polls, "100", "verify").0
}

/// A concurrent deploy to the same branch supersedes this one, and the newer
/// build publishes the converged branch, so no permission beyond `pages: read`
/// and no rebuild is needed.
#[cfg(unix)]
#[test]
fn pages_build_gate_accepts_a_newer_build_that_settles_built() {
    let dir = TempDir::new().unwrap();
    let passed = run_read_only_pages_gate(
        dir.path(),
        "newer",
        &["101 errored", "101 errored", "102 building", "102 built"],
    );
    let stderr = String::from_utf8_lossy(&passed.stderr);
    assert!(passed.status.success(), "{stderr}");
    assert!(String::from_utf8_lossy(&passed.stdout).contains("pages build succeeded for o/r"));
    let work = dir.path().join("newer");
    assert_eq!(gh_stub_rebuilds(&work), 0, "no rebuild may be requested");
    assert_eq!(gh_stub_pushes(&work), 0, "no push is needed");
}

/// With no newer build, a read-only token falls back to the one thing it can do:
/// an empty commit on the branch Pages builds from.
#[cfg(unix)]
#[test]
fn pages_build_gate_recovers_a_read_only_token_with_an_empty_commit() {
    let dir = TempDir::new().unwrap();
    let passed = run_read_only_pages_gate(
        dir.path(),
        "alone",
        &["101 errored", "<rebuild>", "102 building", "102 built"],
    );
    let stderr = String::from_utf8_lossy(&passed.stderr);
    assert!(passed.status.success(), "{stderr}");
    assert!(String::from_utf8_lossy(&passed.stdout).contains("after an empty-commit rebuild"));
    let work = dir.path().join("alone");
    assert_eq!(gh_stub_rebuilds(&work), 1, "pages:write is tried first");
    assert_eq!(gh_stub_pushes(&work), 1);
    let remote = work.join("remote.git");
    assert_eq!(
        remote_git(&remote, &["rev-list", "--count", "gallery-branch"]),
        "2",
        "exactly one commit, on top of the deployed head"
    );
    assert_eq!(
        remote_git(&remote, &["rev-parse", "gallery-branch^{tree}"]),
        remote_git(&remote, &["rev-parse", "gallery-branch~1^{tree}"]),
        "the recovery commit must not change the published tree"
    );

    // Same recovery when the newer build errored too: the baseline moves to it,
    // so its own `errored` is not mistaken for the pushed build.
    let passed = run_read_only_pages_gate(
        dir.path(),
        "newer-errored",
        &["101 errored", "102 errored", "<rebuild>", "103 built"],
    );
    let stderr = String::from_utf8_lossy(&passed.stderr);
    assert!(passed.status.success(), "{stderr}");
    assert_eq!(gh_stub_pushes(&dir.path().join("newer-errored")), 1);
}

/// The empty commit is the last resort: its build failing is a real failure,
/// named, and is not retried with another push.
#[cfg(unix)]
#[test]
fn pages_build_gate_stops_after_one_empty_commit() {
    let dir = TempDir::new().unwrap();
    let failed = run_read_only_pages_gate(
        dir.path(),
        "broken",
        &["101 errored", "<rebuild>", "102 errored"],
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("::error::") && stderr.contains("build 102"),
        "{stderr}"
    );
    assert_eq!(gh_stub_pushes(&dir.path().join("broken")), 1);

    // No recovery path left at all: refused rebuild and refused push.
    let work = dir.path().join("no-access");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("deny-rebuild"), "").unwrap();
    let (refused, posts) =
        run_pages_build_gate(dir.path(), "no-access", &["101 errored"], "100", "verify");
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(!refused.status.success(), "{stderr}");
    assert!(
        stderr.contains("build 101") && stderr.contains("pages:write"),
        "{stderr}"
    );
    assert_eq!(posts, 1);
}

/// The build the recovery push starts can itself be superseded; a newer build
/// that settles `built` publishes the same content, so no second push is due.
#[cfg(unix)]
#[test]
fn pages_build_gate_accepts_a_newer_build_superseding_the_recovery_build() {
    let dir = TempDir::new().unwrap();
    let passed = run_read_only_pages_gate(
        dir.path(),
        "recovery-superseded",
        &[
            "101 errored",
            "<rebuild>",
            "102 errored",
            "103 building",
            "103 built",
        ],
    );
    let stderr = String::from_utf8_lossy(&passed.stderr);
    assert!(passed.status.success(), "{stderr}");
    assert!(String::from_utf8_lossy(&passed.stdout).contains("via newer build 103"));
    assert_eq!(gh_stub_pushes(&dir.path().join("recovery-superseded")), 1);
}

/// GitHub documents that a GITHUB_TOKEN push does not trigger a Pages build. If
/// the push lands and no build follows, the gate must say so and fail, not hang
/// or pass on the deploy's old `errored` build.
#[cfg(unix)]
#[test]
fn pages_build_gate_fails_when_the_recovery_push_starts_no_build() {
    let dir = TempDir::new().unwrap();
    let failed = run_read_only_pages_gate(dir.path(), "no-build", &["101 errored"]);
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("started no Pages build")
            && stderr.contains("build 101")
            && stderr.contains("pages:write"),
        "{stderr}"
    );
    assert_eq!(gh_stub_pushes(&dir.path().join("no-build")), 1);
}

/// A newer build still running at the bound leaves the gallery unproven, and
/// recovering would only supersede it, so it fails with no further wait.
#[cfg(unix)]
#[test]
fn pages_build_gate_fails_within_the_bound_when_a_newer_build_keeps_running() {
    let dir = TempDir::new().unwrap();
    let failed = run_read_only_pages_gate(dir.path(), "running", &["101 errored", "102 building"]);
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(stderr.contains("still running after 3 polls"), "{stderr}");
    let work = dir.path().join("running");
    assert_eq!(gh_stub_rebuilds(&work), 0);
    assert_eq!(gh_stub_pushes(&work), 0);
    // One read of the errored build, one that finds 102, then SETTLE_ATTEMPTS.
    assert_eq!(
        std::fs::read_to_string(work.join("cursor")).unwrap().trim(),
        "5"
    );
}

/// A later deploy can replace the build being waited on; the gate must report and
/// recover from the build it actually read, not the one it first saw.
#[cfg(unix)]
#[test]
fn pages_build_gate_follows_a_build_replaced_while_settling() {
    let dir = TempDir::new().unwrap();
    let passed = run_read_only_pages_gate(
        dir.path(),
        "replaced",
        &["101 building", "102 errored", "<rebuild>", "103 built"],
    );
    let stderr = String::from_utf8_lossy(&passed.stderr);
    assert!(passed.status.success(), "{stderr}");
    assert!(
        stderr.contains("pages build 102 for o/r ended 'errored'"),
        "{stderr}"
    );
    assert!(!stderr.contains("build 101"), "{stderr}");
    assert_eq!(gh_stub_pushes(&dir.path().join("replaced")), 1);
}

/// Every bounded wait after the recovery push fails with the still-running message
/// and never pushes again.
#[cfg(unix)]
#[test]
fn pages_build_gate_bounds_the_waits_after_the_recovery_push() {
    let dir = TempDir::new().unwrap();
    for (label, polls, reads) in [
        (
            "recovery-running",
            &["101 errored", "<rebuild>", "102 building"][..],
            "4",
        ),
        (
            "successor-running",
            &["101 errored", "<rebuild>", "102 errored", "103 building"][..],
            "5",
        ),
    ] {
        let failed = run_read_only_pages_gate(dir.path(), label, polls);
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(!failed.status.success(), "{label}: {stderr}");
        assert!(
            stderr.contains("still running after 3 polls"),
            "{label}: {stderr}"
        );
        let work = dir.path().join(label);
        assert_eq!(gh_stub_pushes(&work), 1, "{label}");
        assert_eq!(
            std::fs::read_to_string(work.join("cursor")).unwrap().trim(),
            reads,
            "{label}: the first read finds the build, then SETTLE_ATTEMPTS"
        );
    }
}

/// When the recovery build's successor errors too, the failure names the last
/// build that errored, and that is still the end of recovery.
#[cfg(unix)]
#[test]
fn pages_build_gate_names_an_errored_successor_of_the_recovery_build() {
    let dir = TempDir::new().unwrap();
    let failed = run_read_only_pages_gate(
        dir.path(),
        "successor-errored",
        &["101 errored", "<rebuild>", "102 errored", "103 errored"],
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("build 103 for o/r ended 'errored' after an empty-commit rebuild"),
        "{stderr}"
    );
    assert_eq!(gh_stub_pushes(&dir.path().join("successor-errored")), 1);
}

/// The "no build followed" failure keeps the earlier build's real status apart
/// from what polling reported.
#[cfg(unix)]
#[test]
fn pages_build_gate_keeps_the_errored_status_apart_from_the_poll_result() {
    let dir = TempDir::new().unwrap();
    let failed = run_read_only_pages_gate(dir.path(), "poll-result", &["101 errored"]);
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("build 101 for o/r ended 'errored' started no Pages build")
            && stderr.contains("(poll result: absent)"),
        "{stderr}"
    );
}

/// Put a real-git wrapper first on a `PATH`, returning that `PATH`. `body` runs
/// before the real `git` (as `$REAL_GIT`), so a test can act at one exact step.
#[cfg(unix)]
fn write_git_shim(work: &Path, body: &str) -> String {
    let located = command("bash")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    assert!(located.status.success(), "git is not on PATH");
    let real_git = String::from_utf8_lossy(&located.stdout).trim().to_owned();
    write_path_shim(
        work,
        "git",
        &format!(
            "#!/usr/bin/env bash\nREAL_GIT={real_git}\n{body}\nexec \"$REAL_GIT\" \"$@\"\n",
            real_git = shell_quote(&real_git),
        ),
    )
}

/// Put an executable `name` holding `script` first on a `PATH`, returning that `PATH`.
#[cfg(unix)]
fn write_path_shim(work: &Path, name: &str, script: &str) -> String {
    let shim_dir = work.join("shim");
    std::fs::create_dir_all(&shim_dir).unwrap();
    let shim = shim_dir.join(name);
    std::fs::write(&shim, script).unwrap();
    std::fs::set_permissions(
        &shim,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .unwrap();
    format!("{}:{}", shim_dir.display(), std::env::var("PATH").unwrap())
}

/// A concurrent deploy that lands between the recovery's fetch and its push wins:
/// the non-forced push is rejected, the deploy survives, and git's reason reaches
/// the log. A `git` shim advances the real remote at exactly that moment.
#[cfg(unix)]
#[test]
fn pages_build_gate_recovery_push_never_overwrites_a_concurrent_deploy() {
    let dir = TempDir::new().unwrap();
    let work = dir.path().join("concurrent");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("deny-rebuild"), "").unwrap();
    write_gallery_remote(&work);
    let remote = work.join("remote.git");
    let concurrent = remote_git(
        &remote,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@e",
            "commit-tree",
            "gallery-branch^{tree}",
            "-p",
            "gallery-branch",
            "-m",
            "concurrent deploy",
        ],
    );
    assert!(
        !concurrent.is_empty() && concurrent.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "commit-tree printed {concurrent:?}"
    );

    let path = write_git_shim(
        &work,
        &format!(
            "case \" $* \" in *' commit-tree '*) \"$REAL_GIT\" -C {remote} update-ref refs/heads/gallery-branch {concurrent} ;; esac",
            remote = shell_quote(remote.display()),
        ),
    );

    let (failed, _) = run_pages_build_gate_with_env(
        dir.path(),
        "concurrent",
        &["101 errored"],
        "100",
        "verify",
        &[("PATH", path)],
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("failed pushing the empty commit to gallery-branch")
            && stderr.contains("rejected"),
        "{stderr}"
    );
    assert_eq!(
        remote_git(&remote, &["rev-parse", "gallery-branch"]),
        concurrent
    );
    assert_eq!(gh_stub_pushes(&work), 0);
}

/// A push the remote refuses reports the remote's reason, with the token that the
/// remote URL carries redacted from anything echoed back.
#[cfg(unix)]
#[test]
fn pages_build_gate_reports_a_refused_push_without_the_token() {
    let dir = TempDir::new().unwrap();
    let work = dir.path().join("refused");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("deny-rebuild"), "").unwrap();
    write_gallery_remote(&work);
    let hook = work.join("remote.git/hooks/pre-receive");
    std::fs::write(
        &hook,
        "#!/usr/bin/env bash\necho 'denied for s3cr3t-value' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(
        &hook,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .unwrap();

    let (failed, _) = run_pages_build_gate_with_env(
        dir.path(),
        "refused",
        &["101 errored"],
        "100",
        "verify",
        &[
            ("GH_TOKEN", "s3cr3t-value".to_owned()),
            (
                "GIT_CONFIG_VALUE_0",
                "https://x-access-token:s3cr3t-value@github.com/o/r.git".to_owned(),
            ),
        ],
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("failed pushing the empty commit") && stderr.contains("denied for ***"),
        "{stderr}"
    );
    assert!(!stderr.contains("s3cr3t-value"), "{stderr}");
    assert_eq!(gh_stub_pushes(&work), 0);
}

/// A missing branch fails at the fetch and says so, instead of a generic failure.
#[cfg(unix)]
#[test]
fn pages_build_gate_reports_a_recovery_fetch_failure() {
    let dir = TempDir::new().unwrap();
    let work = dir.path().join("missing-ref");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("deny-rebuild"), "").unwrap();
    std::fs::write(work.join("pages-branch"), "no-such-branch\n").unwrap();
    write_gallery_remote(&work);
    let (failed, _) =
        run_pages_build_gate(dir.path(), "missing-ref", &["101 errored"], "100", "verify");
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("failed fetching no-such-branch")
            && stderr.contains("couldn't find remote ref"),
        "{stderr}"
    );
    assert_eq!(gh_stub_pushes(&work), 0);
}

/// The Pages source branch comes from an API response and becomes a git ref, so a
/// null, empty, or malformed value is refused before git sees it.
#[cfg(unix)]
#[test]
fn pages_build_gate_rejects_an_unusable_pages_source_branch() {
    let dir = TempDir::new().unwrap();
    for (label, branch) in [("null", "null"), ("empty", ""), ("malformed", "bad..ref")] {
        let work = dir.path().join(label);
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("deny-rebuild"), "").unwrap();
        std::fs::write(work.join("pages-branch"), format!("{branch}\n")).unwrap();
        write_gallery_remote(&work);
        let (failed, _) =
            run_pages_build_gate(dir.path(), label, &["101 errored"], "100", "verify");
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(!failed.status.success(), "{label}: {stderr}");
        assert!(
            stderr.contains("no usable Pages source branch")
                && stderr.contains("pages:write")
                && !stderr.contains("failed fetching"),
            "{label}: {stderr}"
        );
        assert_eq!(gh_stub_pushes(&work), 0, "{label}");
    }
}

/// A rebuild refusal reports GitHub's actual reason rather than assuming one.
#[cfg(unix)]
#[test]
fn pages_build_gate_reports_why_the_rebuild_was_refused() {
    let dir = TempDir::new().unwrap();
    let failed = run_read_only_pages_gate(dir.path(), "refusal", &["101 errored"]);
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(
        stderr.contains("was refused (gh: Resource not accessible by integration (HTTP 403))"),
        "{stderr}"
    );
}

/// Each step of the recovery that can fail before the push names itself and its
/// cause, and leaves the branch alone.
#[cfg(unix)]
#[test]
fn pages_build_gate_names_the_recovery_step_that_failed() {
    let dir = TempDir::new().unwrap();
    for (label, git_arg, expected) in [
        (
            "init-fails",
            "init",
            "failed initializing a working repository: shim refused",
        ),
        (
            "commit-fails",
            "commit-tree",
            "failed creating the empty commit: shim refused",
        ),
    ] {
        let work = dir.path().join(label);
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("deny-rebuild"), "").unwrap();
        write_gallery_remote(&work);
        let path = write_git_shim(
            &work,
            &format!("case \" $* \" in *' {git_arg} '*) echo 'shim refused' >&2; exit 1 ;; esac"),
        );
        let (failed, _) = run_pages_build_gate_with_env(
            dir.path(),
            label,
            &["101 errored"],
            "100",
            "verify",
            &[("PATH", path)],
        );
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(!failed.status.success(), "{label}: {stderr}");
        assert!(stderr.contains(expected), "{label}: {stderr}");
        assert_eq!(gh_stub_pushes(&work), 0, "{label}");
    }

    let work = dir.path().join("source-denied");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("deny-rebuild"), "").unwrap();
    std::fs::write(work.join("deny-pages-source"), "").unwrap();
    write_gallery_remote(&work);
    let (failed, _) = run_pages_build_gate(
        dir.path(),
        "source-denied",
        &["101 errored"],
        "100",
        "verify",
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("failed reading the Pages source branch: gh: Not Found (HTTP 404)"),
        "{stderr}"
    );

    let work = dir.path().join("no-tmp");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("deny-rebuild"), "").unwrap();
    // A shim rather than an unusable TMPDIR: macOS mktemp falls back and succeeds.
    let path = write_path_shim(
        &work,
        "mktemp",
        "#!/usr/bin/env bash\necho 'shim refused' >&2\nexit 1\n",
    );
    let (failed, _) = run_pages_build_gate_with_env(
        dir.path(),
        "no-tmp",
        &["101 errored"],
        "100",
        "verify",
        &[("PATH", path)],
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("could not create a working directory"),
        "{stderr}"
    );
}

/// The recovery's scratch directory lives under `TMPDIR`, whose value reaches the
/// cleanup trap's shell source; a quote in it must not break out of that.
#[cfg(unix)]
#[test]
fn pages_build_gate_cleans_up_under_a_tmpdir_with_a_quote() {
    let dir = TempDir::new().unwrap();
    let work = dir.path().join("quoted");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("deny-rebuild"), "").unwrap();
    write_gallery_remote(&work);
    let tmp = work.join("tmp'; touch injected; '");
    std::fs::create_dir_all(&tmp).unwrap();
    let (failed, _) = run_pages_build_gate_with_env(
        dir.path(),
        "quoted",
        &["101 errored"],
        "100",
        "verify",
        &[("TMPDIR", tmp.display().to_string())],
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(stderr.contains("started no Pages build"), "{stderr}");
    assert_eq!(
        std::fs::read_dir(&tmp).unwrap().count(),
        0,
        "the scratch directory must be removed"
    );
    assert_eq!(gh_stub_pushes(&work), 1);
}

/// The Pages API can stop answering at any point in recovery. That is never a
/// pass on its own, and each failure keeps the facts it can still vouch for.
#[cfg(unix)]
#[test]
fn pages_build_gate_handles_an_api_that_stops_answering_during_recovery() {
    let dir = TempDir::new().unwrap();

    // Looking for a successor to the deploy's build: recovery still goes ahead.
    let passed = run_read_only_pages_gate(
        dir.path(),
        "unreadable-successor",
        &["101 errored", "unreadable", "<rebuild>", "102 built"],
    );
    let stderr = String::from_utf8_lossy(&passed.stderr);
    assert!(passed.status.success(), "{stderr}");
    assert_eq!(gh_stub_pushes(&dir.path().join("unreadable-successor")), 1);

    // Looking for the build the push started: nothing proves it ran.
    let failed = run_read_only_pages_gate(
        dir.path(),
        "unreadable-recovery",
        &["101 errored", "<rebuild>", "unreadable"],
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("build 101 for o/r ended 'errored'")
            && stderr.contains("(poll result: unavailable)"),
        "{stderr}"
    );

    // Looking past an errored recovery build: that build is still the last fact.
    let failed = run_read_only_pages_gate(
        dir.path(),
        "unreadable-after-recovery",
        &["101 errored", "<rebuild>", "102 errored", "unreadable"],
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(!failed.status.success(), "{stderr}");
    assert!(
        stderr.contains("build 102 for o/r ended 'errored' after an empty-commit rebuild"),
        "{stderr}"
    );
    assert_eq!(
        gh_stub_pushes(&dir.path().join("unreadable-after-recovery")),
        1
    );
}

/// Recovery relies on one composition no offline test can run against GitHub: the
/// gate's token is the one that token's deploy used, pushed over the same git
/// transport. Pin that wiring on both deploy paths; the README states the limit.
#[cfg(unix)]
#[test]
fn pages_build_gate_recovery_pushes_with_the_deploys_token_and_transport() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for action in ["visual-docs/action.yml", "visual-docs-pages/action.yml"] {
        let text = std::fs::read_to_string(root.join(action)).unwrap();
        let start = text.find("    - name: Wait for the Pages build").unwrap();
        let rest = &text[start + 4..];
        let step = &rest[..rest.find("\n    - name:").unwrap_or(rest.len())];
        assert!(
            step.contains(
                "GH_TOKEN: ${{ inputs.pages-repository != '' && inputs.pages-token || inputs.github-token }}"
            ),
            "{action}: {step}"
        );
        assert!(
            text.contains("github_token: ${{ inputs.github-token }}")
                && text.contains("personal_token: ${{ inputs.pages-token }}"),
            "{action} must deploy with the two tokens the gate selects between"
        );
    }
    let script = std::fs::read_to_string(root.join("scripts/visual-docs-pages-build.sh")).unwrap();
    assert!(
        script.contains(r#"remote="https://x-access-token:${GH_TOKEN:-}@github.com/${REPO}.git""#)
            && script
                .contains(r#"git -C "$work" push -q "$remote" "${commit}:refs/heads/${branch}""#),
        "the recovery must be a real, non-forced git push authenticated by GH_TOKEN"
    );
}

/// `pages: write` keeps its single rebuild when nothing newer was queued, and
/// never reaches for the branch.
#[cfg(unix)]
#[test]
fn pages_build_gate_with_pages_write_requests_exactly_one_rebuild() {
    let dir = TempDir::new().unwrap();
    let (passed, posts) = run_pages_build_gate(
        dir.path(),
        "writer",
        &["101 errored", "<rebuild>", "102 built"],
        "100",
        "verify",
    );
    let stderr = String::from_utf8_lossy(&passed.stderr);
    assert!(passed.status.success(), "{stderr}");
    assert!(String::from_utf8_lossy(&passed.stdout).contains("after a rebuild"));
    assert_eq!(posts, 1);
    assert_eq!(gh_stub_pushes(&dir.path().join("writer")), 0);
}

/// The coalescing has to be wired end to end to be worth anything: report lanes
/// must hand galleries off instead of pushing, exactly one job must push them,
/// and that job must be able to observe the resulting Pages build.
#[test]
fn coalesced_pages_deploy_is_wired_through_the_reusable_workflow() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let reusable =
        std::fs::read_to_string(root.join(".github/workflows/visual-docs-reusable.yml")).unwrap();
    let report = std::fs::read_to_string(root.join("visual-docs/action.yml")).unwrap();
    let deploy = std::fs::read_to_string(root.join("visual-docs-pages/action.yml")).unwrap();
    let scaffold = {
        let dir = TempDir::new().unwrap();
        let (result, _) = invoke(&["screencomp", "init", "--dir", &path_str(dir.path())]);
        assert_eq!(result.unwrap(), 0);
        std::fs::read_to_string(dir.path().join(".github/workflows/visual-docs.yml")).unwrap()
    };

    // Each lane hands off under a name the deploy job's default pattern matches.
    assert!(
        reusable.contains("pages-artifact: ${{ matrix.project && format('screencomp-gallery-{0}-{1}', matrix.project, matrix.arch) || format('screencomp-gallery-{0}', matrix.arch) }}"),
        "report lanes must hand their gallery off instead of pushing it"
    );
    assert!(
        deploy.contains("default: screencomp-gallery-*"),
        "the deploy action must collect the artifacts the lanes hand off"
    );

    // Nothing else may push: every per-lane deploy is gated on hand-off being off,
    // which is also what keeps a caller composing `visual-docs` alone unaffected.
    let per_lane_pushes = report
        .match_indices("uses: peaceiris/actions-gh-pages@v4")
        .count();
    assert_eq!(per_lane_pushes, 4, "the four per-lane deploy steps");
    assert_eq!(
        report.match_indices("inputs.pages-artifact == ''").count(),
        7,
        "each per-lane deploy, its build gate, and the preview wait must be gated on direct-deploy mode"
    );

    // One push for the whole run, at the branch root: the merged artifacts already
    // carry each lane's subpath, so a destination_dir would nest them twice.
    assert_eq!(
        deploy
            .match_indices("uses: peaceiris/actions-gh-pages@v4")
            .count(),
        2,
        "same-repository and external hosting, one push each"
    );
    assert!(
        !deploy.contains("\n        destination_dir:"),
        "the coalesced push must publish at the branch root"
    );
    assert_eq!(deploy.match_indices("keep_files: true").count(), 2);

    // The job runs even when a lane failed the strict drift gate — the gallery and
    // the comment a reviewer needs must still publish.
    assert!(
        reusable.contains(
            "if: ${{ !cancelled() && inputs.pages && inputs.publish && needs.report.result != 'skipped' }}"
        ),
        "a drifted lane must still get its gallery published"
    );
    assert!(
        reusable.contains("needs: [pages-preflight, arches, report]")
            && reusable.contains("uses: nickderobertis/screencomp/visual-docs-pages@v0"),
        "the deploy job must run after every report lane"
    );

    // Observing the build needs pages:read, which only the CALLER can grant. A
    // called job that declares a permission the caller withheld fails the whole
    // run at parse time, so the deploy job must declare none and inherit — else
    // every existing caller breaks on upgrade — while the scaffold grants it.
    let deploy_job = reusable.split("  deploy-pages:").nth(1).unwrap();
    let deploy_job = deploy_job
        .split_once("    steps:")
        .expect("the deploy job must have steps")
        .0;
    assert!(
        !deploy_job
            .lines()
            .any(|line| line.trim_start().starts_with("permissions:")),
        "declaring permissions on the deploy job breaks callers that granted less: {deploy_job}"
    );
    assert!(
        scaffold.contains("pages: read"),
        "the scaffolded caller must grant pages:read: {scaffold}"
    );

    // External hosting keeps working on the one token it already had.
    assert!(
        reusable.contains("pages-repository: ${{ inputs.pages-repository }}")
            && reusable.contains("pages-token: ${{ secrets.pages-token }}")
            && deploy.contains("personal_token: ${{ inputs.pages-token }}")
            && deploy.contains("external_repository: ${{ inputs.pages-repository }}")
    );
    assert!(
        deploy.contains("visual-docs-pages-build.sh\" record")
            && deploy.contains("visual-docs-pages-build.sh\" verify"),
        "the deploy must be gated on the Pages build it triggers"
    );

    // peaceiris pushes no commit when the published bytes are unchanged, so no
    // build starts. Gating on the branch head moving keeps a healthy no-op re-run
    // from waiting for a build that never comes and then blaming the Pages source.
    assert!(
        deploy.contains("if: ${{ steps.published.outputs.published == 'true' }}"),
        "the gate must only run when the deploy actually published a commit"
    );
    assert_eq!(
        deploy.match_indices("refs/heads/${BRANCH}").count(),
        2,
        "the head is read before and after the push, on the branch peaceiris wrote"
    );
    assert!(
        deploy.contains("publish-branch must be a plain branch name"),
        "publish-branch reaches a refs/heads/ lookup, so validate it at the boundary"
    );
}

/// Execute the coalesced deploy's no-op detection against a REAL local git
/// remote. Only the remote URL is substituted; the ref lookup and the
/// published/not-published decision are the shipped shell.
///
/// This is the step that keeps a healthy re-run of an unchanged gallery from
/// waiting out the gate's budget and then blaming the caller's Pages source:
/// peaceiris pushes no commit when the bytes match, so no build starts.
#[cfg(unix)]
#[test]
fn coalesced_deploy_detects_a_push_that_published_nothing() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let action = std::fs::read_to_string(root.join("visual-docs-pages/action.yml")).unwrap();
    let dir = TempDir::new().unwrap();
    let remote = dir.path().join("gallery");
    std::fs::create_dir_all(&remote).unwrap();
    std::fs::write(remote.join("index.html"), "gallery").unwrap();

    let git = |args: Vec<&str>| {
        assert!(
            command("git")
                .args(&args)
                .current_dir(&remote)
                .status()
                .unwrap()
                .success(),
            "git {args:?}"
        );
    };
    git(vec!["init", "-q"]);
    git(vec!["config", "user.name", "Test"]);
    git(vec!["config", "user.email", "test@example.com"]);
    git(vec!["add", "."]);
    git(vec!["commit", "-qm", "gallery"]);
    git(vec!["branch", "-M", "gh-pages"]);

    let script = action_step_script(&action, "Check whether anything was published").replace(
        "\"https://x-access-token:${GH_TOKEN}@github.com/${REPO}.git\"",
        &format!("\"{}\"", remote.display()),
    );
    let run = |before: &str, label: &str| {
        let output_file = dir.path().join(format!("out-{label}"));
        let result = command("bash")
            .arg("-c")
            .arg(&script)
            .env("REPO", "docs/galleries")
            .env("BRANCH", "gh-pages")
            .env("BEFORE", before)
            .env("GH_TOKEN", "token")
            .env("GITHUB_OUTPUT", &output_file)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        (
            std::fs::read_to_string(&output_file).unwrap(),
            String::from_utf8(result.stdout).unwrap(),
        )
    };

    // The push moved nothing: no commit, so no Pages build, so nothing to gate.
    let (outputs, stdout) = run(&head_of(&remote), "unchanged");
    assert!(outputs.contains("published=false"), "{outputs}");
    assert!(
        stdout.contains("no commit, no build to gate on"),
        "{stdout}"
    );

    // A real deploy moves the branch head, and only then is there a build to wait
    // for.
    let stale = head_of(&remote);
    std::fs::write(remote.join("index.html"), "new gallery").unwrap();
    git(vec!["add", "."]);
    git(vec!["commit", "-qm", "deploy"]);
    let (outputs, stdout) = run(&stale, "published");
    assert!(outputs.contains("published=true"), "{outputs}");
    assert!(stdout.contains("published gh-pages"), "{stdout}");

    // A branch that does not exist yet (the very first deploy) reads as empty,
    // which must still count as published rather than silently skipping the gate.
    let (outputs, _) = run("", "first-deploy");
    assert!(outputs.contains("published=true"), "{outputs}");
}

/// A caller composing `visual-docs` on its own still deploys per lane, and that
/// path pushed and returned without ever observing the Pages build it started —
/// the original defect, on the route the coalesced deploy does not take. Gating it
/// through the SAME shipped script is what keeps the two from diverging, so hold
/// the shell byte-identical: an edit to one path that skips the other fails here.
#[cfg(unix)]
#[test]
fn pages_build_gate_is_identical_on_both_deploy_paths() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let direct = std::fs::read_to_string(root.join("visual-docs/action.yml")).unwrap();
    let coalesced = std::fs::read_to_string(root.join("visual-docs-pages/action.yml")).unwrap();

    for step in [
        "Record the current Pages build",
        "Check whether anything was published",
        "Wait for the Pages build",
    ] {
        assert_eq!(
            action_step_script(&direct, step),
            action_step_script(&coalesced, step),
            "the '{step}' step must be the same shell on both deploy paths"
        );
    }

    // Order is the contract: read the build id and branch head BEFORE the push,
    // compare and wait after it. A gate that ran before its own deploy would
    // observe the previous run's build and pass on a broken one.
    let index = |needle: &str| direct.find(needle).unwrap_or_else(|| panic!("{needle}"));
    assert!(
        index("    - name: Record the current Pages build")
            < index("    - name: Deploy canonical gallery")
            && index("    - name: Deploy PR preview gallery externally")
                < index("    - name: Check whether anything was published")
            && index("    - name: Check whether anything was published")
                < index("    - name: Wait for the Pages build"),
        "the direct deploy must be sandwiched by its build gate"
    );
    // The build settling is what the preview URL is waiting on, so gate first.
    assert!(
        index("    - name: Wait for the Pages build")
            < index("    - name: Wait for the PR preview to go live")
    );
    // The gate reads the branch peaceiris writes, and the direct deploys leave
    // `publish_branch` at its default — so no new input, and no way to configure
    // the two out of step.
    assert!(
        !direct.contains("publish_branch:") && direct.contains("BRANCH: gh-pages"),
        "the direct deploy's gallery branch is peaceiris's default"
    );
}

/// Drive the direct per-lane deploy's gate end to end: the shipped step scripts,
/// a real local git remote for the branch-head reads, and a stub `gh` for the
/// build status. An errored build must fail the lane rather than let it return
/// green with the gallery unpublished.
#[cfg(unix)]
#[test]
fn direct_per_lane_deploy_fails_when_its_pages_build_errors() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let action = std::fs::read_to_string(root.join("visual-docs/action.yml")).unwrap();
    let dir = TempDir::new().unwrap();
    let remote = dir.path().join("gallery");
    std::fs::create_dir_all(&remote).unwrap();
    std::fs::write(remote.join("index.html"), "gallery").unwrap();

    let git = |args: Vec<&str>| {
        assert!(
            command("git")
                .args(&args)
                .current_dir(&remote)
                .status()
                .unwrap()
                .success(),
            "git {args:?}"
        );
    };
    git(vec!["init", "-q"]);
    git(vec!["config", "user.name", "Test"]);
    git(vec!["config", "user.email", "test@example.com"]);
    git(vec!["add", "."]);
    git(vec!["commit", "-qm", "gallery"]);
    git(vec!["branch", "-M", "gh-pages"]);

    // Only the remote URL is substituted; every decision below is the shipped
    // shell. `$GITHUB_ACTION_PATH` is where the runner unpacks the action, which
    // is how it reaches the sibling script.
    let local = |step: &str| {
        action_step_script(&action, step).replace(
            "\"https://x-access-token:${GH_TOKEN}@github.com/${REPO}.git\"",
            &format!("\"{}\"", remote.display()),
        )
    };
    let step = |script: &str, label: &str, polls: &[&str], envs: &[(&str, &str)]| {
        let work = dir.path().join(label);
        let stub = write_gh_stub(&work, polls);
        let output_file = dir.path().join(format!("out-{label}"));
        std::fs::write(&output_file, "").unwrap();
        let mut bash = command("bash");
        bash.arg("-c")
            .arg(script)
            .env("WORK", &work)
            .env("GH_BIN", &stub)
            .env("GITHUB_ACTION_PATH", root.join("visual-docs"))
            .env("REPO", "docs/galleries")
            .env("BRANCH", "gh-pages")
            .env("GH_TOKEN", "token")
            .env("POLL_SECONDS", "0")
            .env("APPEAR_ATTEMPTS", "3")
            .env("SETTLE_ATTEMPTS", "3")
            .env("GITHUB_OUTPUT", &output_file);
        for (key, value) in envs {
            bash.env(key, value);
        }
        let result = bash.output().unwrap();
        (
            result,
            std::fs::read_to_string(&output_file).unwrap(),
            gh_stub_rebuilds(&work),
        )
    };

    // Before the push: the build already published, plus the branch head.
    let (recorded, outputs, _) = step(
        &local("Record the current Pages build"),
        "before",
        &["100 built"],
        &[],
    );
    assert!(
        recorded.status.success(),
        "{}",
        String::from_utf8_lossy(&recorded.stderr)
    );
    assert!(outputs.contains("build=100"), "{outputs}");
    let before = output_value(&outputs, "head");
    assert!(!before.is_empty(), "{outputs}");

    // peaceiris pushes this lane's gallery.
    std::fs::write(remote.join("index.html"), "new gallery").unwrap();
    git(vec!["add", "."]);
    git(vec!["commit", "-qm", "deploy"]);

    let (checked, outputs, _) = step(
        &local("Check whether anything was published"),
        "published",
        &["100 built"],
        &[("BEFORE", &before)],
    );
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert!(outputs.contains("published=true"), "{outputs}");

    // The gate. A build that errors even after the one retry means this lane's
    // gallery was never published, so the lane must go red.
    let (failed, _, rebuilds) = step(
        &local("Wait for the Pages build"),
        "errored",
        &["101 errored", "<rebuild>", "102 errored"],
        &[("PREVIOUS_BUILD", "100")],
    );
    assert!(
        !failed.status.success(),
        "a direct per-lane deploy must fail when its Pages build errors"
    );
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(
        stderr.contains("::error::") && stderr.contains("the published gallery is stale"),
        "{stderr}"
    );
    assert_eq!(rebuilds, 1, "a superseded build is retried exactly once");

    // The same wiring passes once the build settles, so the gate costs a healthy
    // lane nothing but the wait.
    let (ok, _, rebuilds) = step(
        &local("Wait for the Pages build"),
        "built",
        &["101 building", "101 built"],
        &[("PREVIOUS_BUILD", "100")],
    );
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    assert!(String::from_utf8_lossy(&ok.stdout).contains("pages build succeeded"));
    assert_eq!(rebuilds, 0);

    // A re-run that publishes nothing pushes no commit, so there is no build to
    // wait for and the gate is skipped rather than blaming the Pages source.
    let (noop, outputs, _) = step(
        &local("Check whether anything was published"),
        "noop",
        &["100 built"],
        &[("BEFORE", &head_of(&remote))],
    );
    assert!(noop.status.success());
    assert!(outputs.contains("published=false"), "{outputs}");
}

/// The current commit of a local git repository.
#[cfg(unix)]
fn head_of(repo: &Path) -> String {
    let out = command("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(repo)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

// A capture container bind-mounts the consumer's working tree, so it runs as the
// invoking user rather than root. That mapping works only as a package of four:
//
//   1. `--user <uid>:<gid>` from the host;
//   2. the `/work/node_modules` mask is a host directory the caller created (an
//      anonymous Docker volume is created root-owned, so `npm ci` gets EACCES);
//   3. `HOME` points at a host directory the caller created (the mapped uid has
//      no passwd entry in the image, so npm resolves no writable home);
//   4. whatever created that scratch removes it however it exits.
//
// Five files publish that invocation and nothing reconciles them, so the checks
// below hold each to the contract rather than to another copy's text. The
// container boundary itself is proven by the demo journey AGENTS.md requires
// before release; this suite runs none.

/// Shell logical lines: comments dropped (they quote the *old* form as the
/// anti-pattern) and `\`-continuations joined, so one `docker run` is one line.
fn shell_logical_lines(script: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut pending = String::new();
    for raw in script.lines() {
        let line = raw.trim();
        if line.starts_with('#') {
            continue;
        }
        match line.strip_suffix('\\') {
            Some(head) => {
                pending.push_str(head.trim_end());
                pending.push(' ');
            }
            None => {
                pending.push_str(line);
                lines.push(std::mem::take(&mut pending));
            }
        }
    }
    if !pending.is_empty() {
        lines.push(pending);
    }
    lines
}

/// Split a `docker run` line into flags and values, keeping a `$(...)`
/// substitution whole: `--user "$(id -u):$(id -g)"` is one value, not three.
fn docker_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut depth = 0usize;
    let mut previous = ' ';
    for c in line.chars() {
        match c {
            '(' if previous == '$' => {
                depth += 1;
                token.push(c);
            }
            ')' if depth > 0 => {
                depth -= 1;
                token.push(c);
            }
            _ if c.is_whitespace() && depth == 0 => {
                if !token.is_empty() {
                    tokens.push(std::mem::take(&mut token));
                }
            }
            _ => token.push(c),
        }
        previous = c;
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    tokens
}

fn unquote(token: &str) -> String {
    token.trim_matches(|c| c == '"' || c == '\'').to_owned()
}

/// The values a repeated `docker run` flag was given (`-v`, `--user`, `-e`).
fn flag_values(tokens: &[String], flag: &str) -> Vec<String> {
    tokens
        .windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| unquote(&pair[1]))
        .collect()
}

/// The right-hand side of `name=...`, so the check works whatever the copy calls
/// its variables.
fn shell_assignment(lines: &[String], name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    lines
        .iter()
        .find_map(|line| line.trim().strip_prefix(&prefix).map(unquote))
}

/// The first `$var` / `${var}` referenced in a word, e.g. the scratch variable in
/// `"$capture_scratch/node_modules:/work/node_modules"`.
fn first_shell_var(word: &str) -> Option<String> {
    let after = &word[word.find('$')? + 1..];
    let name: String = after
        .strip_prefix('{')
        .unwrap_or(after)
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    (!name.is_empty()).then_some(name)
}

/// `${var}` and `$var` are the same reference; compare paths in one spelling.
fn normalize_vars(word: &str) -> String {
    word.replace("${", "$").replace('}', "")
}

fn references(word: &str, var: &str) -> bool {
    normalize_vars(word).contains(&format!("${var}"))
}

/// Every directory the script creates on the host, so the check can ask whether
/// each mount the container needs already exists (Docker creates a missing one
/// as root).
fn host_dirs_created(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.trim_start().starts_with("mkdir"))
        .flat_map(|line| line.split_whitespace().skip(1))
        .filter(|arg| !arg.starts_with('-'))
        .map(unquote)
        .collect()
}

/// Who removes the host scratch a copy creates: the script itself, or the caller
/// it hands the tree back to — a CI runner that discards its whole workspace, or
/// a reader following a commented example in their own shell.
#[derive(Clone, Copy)]
enum Scratch {
    RemovedByTheScript,
    ReclaimedByTheCaller,
}

/// Hold one capture script to the four-part contract above. Semantic, not
/// textual: variable names, ordering, wording and mount points are all the
/// copy's own choice — losing any of the four parts is what fails.
fn assert_capture_runs_as_the_host_user(label: &str, script: &str, scratch_owner: Scratch) {
    let lines = shell_logical_lines(script);
    let docker = docker_tokens(
        lines
            .iter()
            .find(|line| line.contains("docker run"))
            .unwrap_or_else(|| panic!("{label}: no `docker run` capture invocation")),
    );

    // 1. The mapping may be written inline or reached through a variable the
    //    script assigns, so follow one level of assignment before concluding it
    //    is not the host's ids.
    let users = flag_values(&docker, "--user");
    let user = match users.as_slice() {
        [only] => only.clone(),
        _ => panic!("{label}: capture container does not run as the host user (no --user)"),
    };
    let maps_host_ids = |value: &str| value.contains("id -u") && value.contains("id -g");
    let user_is_host = maps_host_ids(&user)
        || first_shell_var(&user)
            .and_then(|var| shell_assignment(&lines, &var))
            .is_some_and(|value| maps_host_ids(&value));
    assert!(
        user_is_host,
        "{label}: --user {user} is not the invoking host uid:gid"
    );

    // 2. node_modules is masked by a host directory the script created — never an
    //    anonymous volume, which under --user is root-owned and unwritable.
    let mounts = flag_values(&docker, "-v");
    assert!(
        !mounts.iter().any(|mount| !mount.contains(':')),
        "{label}: anonymous volume mount cannot be written under --user: {mounts:?}"
    );
    let mask = mounts
        .iter()
        .find(|mount| mount.ends_with(":/work/node_modules"))
        .unwrap_or_else(|| panic!("{label}: nothing masks /work/node_modules: {mounts:?}"));
    let mask_source = mask.rsplit_once(':').expect("mount has a destination").0;
    let scratch = first_shell_var(mask_source).unwrap_or_else(|| {
        panic!("{label}: the node_modules mask {mask_source} is not a host scratch directory")
    });
    let scratch_value = shell_assignment(&lines, &scratch)
        .unwrap_or_else(|| panic!("{label}: ${scratch} is never assigned"));
    assert!(
        scratch_value.contains("mktemp -d"),
        "{label}: ${scratch} is not a private host scratch directory: {scratch_value}"
    );
    let created = host_dirs_created(&lines);
    assert!(
        created
            .iter()
            .any(|dir| references(dir, &scratch) && dir.ends_with("/node_modules")),
        "{label}: the node_modules mask is never created on the host, so Docker \
         creates it root-owned: {created:?}"
    );
    // The mask's destination is inside the bind-mounted tree, and Docker
    // materializes a missing bind-mount destination as root — leaving exactly the
    // residue the user mapping exists to prevent. The caller creates it too.
    assert!(
        created.iter().any(|dir| !references(dir, &scratch)
            && (dir == "node_modules" || dir.ends_with("/node_modules"))),
        "{label}: the /work/node_modules mountpoint is never created in the tree, \
         so Docker creates it root-owned under the bind mount: {created:?}"
    );

    // 3. HOME is a host directory under that scratch, so the package manager has
    //    somewhere to write (the mapped uid has no passwd entry in the image).
    let home = flag_values(&docker, "-e")
        .into_iter()
        .find_map(|env| env.strip_prefix("HOME=").map(str::to_owned))
        .unwrap_or_else(|| panic!("{label}: capture container sets no writable HOME"));
    let (home_source, home_dest) = mounts
        .iter()
        .filter_map(|mount| mount.rsplit_once(':'))
        .find(|(_, dest)| home == *dest || home.starts_with(&format!("{dest}/")))
        .unwrap_or_else(|| panic!("{label}: HOME={home} is not on a host mount: {mounts:?}"));
    assert_eq!(
        first_shell_var(home_source).as_deref(),
        Some(scratch.as_str()),
        "{label}: HOME={home} is not backed by the ${scratch} host scratch"
    );
    let home_on_host = normalize_vars(&format!("{home_source}{}", &home[home_dest.len()..]));
    assert!(
        created
            .iter()
            .any(|dir| normalize_vars(dir) == home_on_host),
        "{label}: the HOME directory {home_on_host} is never created on the host, \
         so Docker creates it root-owned: {created:?}"
    );

    // 4. Whatever created the scratch removes it, however the script exits —
    //    except where the caller reclaims the whole tree around it instead.
    if matches!(scratch_owner, Scratch::ReclaimedByTheCaller) {
        return;
    }
    assert!(
        lines.iter().any(|line| {
            line.contains("trap")
                && line.contains("rm -rf")
                && line.contains(&scratch)
                && line.trim_end().ends_with("EXIT")
        }),
        "{label}: ${scratch} is not removed on exit"
    );
}

#[test]
fn example_hook_captures_as_the_host_user() {
    // Not documentation: sync-demo.yml installs this file verbatim as the demo
    // repository's real .githooks/pre-push, so a regression here is a live defect.
    let example = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/pre-push");
    let hook = std::fs::read_to_string(&example)
        .expect("the copy-paste hook template must exist in this repo");
    assert_capture_runs_as_the_host_user("examples/pre-push", &hook, Scratch::RemovedByTheScript);
}

/// A file this repository ships, read from the checkout rather than a fixture:
/// the copies below are held to the contract as they are published.
fn repo_file(relative: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{relative}: {err}"))
}

/// The shipped text from `start` through `end`, lifted out of the column its
/// file keeps it in — YAML block indentation, the `#` of a commented example, or
/// a fenced snippet's margin — so what is left is the shell the copy publishes.
fn shipped_block(source: &str, start: &str, end: &str) -> String {
    let start_at = source
        .find(start)
        .unwrap_or_else(|| panic!("no shipped block starting `{start}`"));
    let line_at = source[..start_at]
        .rfind('\n')
        .map_or(0, |newline| newline + 1);
    let margin = &source[line_at..start_at];
    let block = &source[line_at..];
    let end_at = block
        .find(end)
        .unwrap_or_else(|| panic!("no shipped block ending `{end}`"))
        + end.len();
    block[..end_at]
        .lines()
        .map(|line| {
            line.strip_prefix(margin)
                .unwrap_or_else(|| line.trim_start())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One shipped copy of the capture invocation: the shell it publishes, whatever
/// its file sets around that shell, and who owns the scratch it creates.
struct CaptureCopy {
    label: &'static str,
    script: String,
    scratch_owner: Scratch,
}

/// The reseed capture in `sync-demo.yml`, composed from the two places the
/// workflow keeps it: the setup runs once, the `docker run` once per arch inside
/// the loop between them.
fn sync_demo_capture() -> CaptureCopy {
    let workflow = repo_file(".github/workflows/sync-demo.yml");
    let setup = shipped_block(
        &workflow,
        r#"host_user="$(id -u):$(id -g)""#,
        r#""$scratch/home" node_modules"#,
    );
    let capture = shipped_block(
        &workflow,
        r#"docker run --rm --platform="$platform""#,
        r#"bash capture.sh""#,
    );
    CaptureCopy {
        label: ".github/workflows/sync-demo.yml",
        script: format!("{setup}\n{capture}"),
        // A reseed runs in a throwaway job workspace the runner discards whole.
        scratch_owner: Scratch::ReclaimedByTheCaller,
    }
}

#[test]
fn the_workflow_and_documented_copies_run_as_the_host_user() {
    // The two executable hooks have their own tests above; these three are the
    // copies a reader or a runner follows instead, and they drift from the hooks
    // the same way — silently, one file at a time.
    let readme = repo_file("README.md");
    let example_workflow = repo_file("examples/visual-docs.yml");
    let copies = [
        sync_demo_capture(),
        CaptureCopy {
            label: "README.md",
            script: shipped_block(
                &readme,
                r#"scratch="$(mktemp -d)"; trap"#,
                "npx playwright test'",
            ),
            scratch_owner: Scratch::RemovedByTheScript,
        },
        CaptureCopy {
            label: "examples/visual-docs.yml",
            script: shipped_block(
                &example_workflow,
                r#"scratch="$(mktemp -d)""#,
                r#"rm -rf "$scratch""#,
            ),
            // A reader pastes this into their own shell and removes the scratch
            // with the `rm -rf` the example ends on.
            scratch_owner: Scratch::ReclaimedByTheCaller,
        },
    ];
    for copy in &copies {
        assert_capture_runs_as_the_host_user(copy.label, &copy.script, copy.scratch_owner);
    }
}

#[test]
fn the_in_container_capture_script_needs_no_root() {
    // demo/capture.sh runs *inside* the capture container, which now runs under
    // the caller's uid: an install step that shells out to the system package
    // manager (`playwright install --with-deps`) would fail there, and the pinned
    // image already ships the browser and its dependencies.
    let script = shell_logical_lines(&repo_file("demo/capture.sh")).join("\n");
    for root_only in ["--with-deps", "sudo ", "apt-get", "apt "] {
        assert!(
            !script.contains(root_only),
            "demo/capture.sh runs as the invoking uid inside the container, which cannot `{root_only}`: {script}"
        );
    }
}

/// The oldest cargo-binstall the `justfile` accepts.
fn min_binstall_version() -> String {
    let output = command("just")
        .args(["--evaluate", "cargo_binstall_min_version"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Why these tests cannot use `binstall`, or `Ok` when they can.
fn check_binstall(binstall: &Path) -> Result<(), String> {
    let numbers = |version: &str| -> Option<Vec<u64>> {
        let parts = version.trim().split('.').map(|part| part.parse().ok());
        parts.collect()
    };
    let output = command(binstall)
        .arg("-V")
        .output()
        .map_err(|error| format!("cannot run cargo-binstall: {error}; run 'just bootstrap'"))?;
    let have = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let min = min_binstall_version();
    if numbers(&have).is_some_and(|have| have >= numbers(&min).unwrap()) {
        return Ok(());
    }
    Err(format!(
        "cargo-binstall on PATH reports version '{have}', but these tests need {min} or newer; run 'just bootstrap'"
    ))
}

fn require_binstall() {
    if let Err(problem) = check_binstall(Path::new("cargo-binstall")) {
        panic!("{problem}");
    }
}

/// Drives `scripts/binstall.sh` and the real cargo-binstall under Git Bash, where
/// signals do not reach native processes and the watchdog needs `taskkill`.
#[cfg(windows)]
mod binstall_on_windows {
    use std::io::{Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use tempfile::TempDir;

    use super::{command, require_binstall};

    /// Explicit because `bash` alone resolves to System32's WSL launcher.
    const GIT_BASH: &str = r"C:\Program Files\Git\bin\bash.exe";
    const DEADLINE: Duration = Duration::from_secs(120);

    #[derive(Clone, Copy)]
    enum Reply {
        Status(u16),
        Hang,
    }

    fn read_request(stream: &mut TcpStream) {
        let mut request = Vec::new();
        let mut buffer = [0_u8; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => request.extend_from_slice(&buffer[..read]),
            }
        }
    }

    fn respond(stream: &mut TcpStream, status: u16, body: &[u8]) {
        let head = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body);
    }

    /// A tgz holding the real `screencomp.exe` at its root.
    fn package(dir: &Path) -> Vec<u8> {
        std::fs::copy(env!("CARGO_BIN_EXE_screencomp"), dir.join("screencomp.exe")).unwrap();
        let tgz = dir.join("package.tgz");
        let status = command("tar")
            .arg("-czf")
            .arg(&tgz)
            .arg("-C")
            .arg(dir)
            .arg("screencomp.exe")
            .status()
            .unwrap();
        assert!(status.success());
        std::fs::read(tgz).unwrap()
    }

    struct Connections {
        opened: AtomicUsize,
        closed: AtomicUsize,
    }

    /// Serves the failure until `recover_after` shows the script backing off.
    fn start_server(
        reply: Reply,
        recover_after: Option<PathBuf>,
        body: Vec<u8>,
    ) -> (String, Arc<Connections>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/screencomp.tgz", listener.local_addr().unwrap());
        let connections = Arc::new(Connections {
            opened: AtomicUsize::new(0),
            closed: AtomicUsize::new(0),
        });
        let shared = Arc::clone(&connections);
        let body = Arc::new(body);
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let shared = Arc::clone(&shared);
                let body = Arc::clone(&body);
                let recover_after = recover_after.clone();
                std::thread::spawn(move || {
                    read_request(&mut stream);
                    let recovered = recover_after.is_some_and(|log| {
                        std::fs::read_to_string(log).is_ok_and(|text| text.contains("retrying in"))
                    });
                    if recovered {
                        respond(&mut stream, 200, &body);
                        return;
                    }
                    match reply {
                        Reply::Status(status) => respond(&mut stream, status, b"failure"),
                        Reply::Hang => {
                            shared.opened.fetch_add(1, Ordering::SeqCst);
                            let mut sink = [0_u8; 64];
                            while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
                            shared.closed.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                });
            }
        });
        (url, connections)
    }

    struct Run {
        work: TempDir,
        code: Option<i32>,
        stderr: String,
        output: String,
        elapsed: Duration,
        connections: Arc<Connections>,
    }

    fn binstall(reply: Reply, recovers: bool, attempt_timeout: &str) -> Run {
        require_binstall();
        let work = TempDir::new().unwrap();
        let manifest = work.path().join("crate");
        std::fs::create_dir_all(manifest.join("src")).unwrap();
        std::fs::write(manifest.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(
            manifest.join("Cargo.toml"),
            "[package]\nname = \"screencomp\"\nversion = \"9.9.9\"\nedition = \"2021\"\n",
        )
        .unwrap();
        let stdout_path = work.path().join("stdout");
        let stderr_path = work.path().join("stderr");
        let body = package(work.path());
        let (url, connections) = start_server(reply, recovers.then(|| stderr_path.clone()), body);
        let mut cmd = command(GIT_BASH);
        cmd.arg("scripts/binstall.sh")
            .args(["--no-confirm", "--allow-insecure-http", "--no-track"])
            .args(["--strategies", "crate-meta-data"])
            .args(["--disable-strategies", "compile,quick-install"])
            .args(["--no-discover-github-token", "--disable-telemetry"])
            .args(["--maximum-resolution-timeout", "120"])
            .arg("--manifest-path")
            .arg(&manifest)
            .args(["--pkg-url", &url, "--pkg-fmt", "tgz"])
            .args(["--bin-dir", "{ bin }{ binary-ext }"])
            .arg("--root")
            .arg(work.path().join("root"))
            .arg("screencomp")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env_remove("GITHUB_TOKEN")
            .env_remove("GH_TOKEN")
            .env("CARGO_HOME", work.path().join("cargo-home"))
            .env("SCREENCOMP_BINSTALL_ATTEMPT_TIMEOUT", attempt_timeout)
            .env("SCREENCOMP_BINSTALL_RETRY_BASE_MS", "20")
            .env("SCREENCOMP_BINSTALL_RETRY_CAP_MS", "80")
            .stdout(std::fs::File::create(&stdout_path).unwrap())
            .stderr(std::fs::File::create(&stderr_path).unwrap());
        let started = Instant::now();
        let mut child = cmd.spawn().unwrap();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if started.elapsed() > DEADLINE {
                let _ = child.kill();
                let _ = child.wait();
                panic!(
                    "binstall.sh had not exited by {DEADLINE:?}; stderr so far:\n{}",
                    std::fs::read_to_string(&stderr_path).unwrap_or_default()
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let elapsed = started.elapsed();
        let stderr = std::fs::read_to_string(&stderr_path).unwrap();
        let stdout = std::fs::read_to_string(&stdout_path).unwrap();
        Run {
            code: status.code(),
            output: format!("stdout:\n{stdout}\nstderr:\n{stderr}"),
            stderr,
            elapsed,
            connections,
            work,
        }
    }

    /// The real `cargo-binstall.exe`, zipped as its release asset is.
    fn binstall_zip(dir: &Path) -> Vec<u8> {
        require_binstall();
        let found = command("where").arg("cargo-binstall").output().unwrap();
        assert!(found.status.success(), "cargo-binstall is not on PATH");
        let text = String::from_utf8_lossy(&found.stdout).into_owned();
        let real = text.lines().next().unwrap().trim().to_owned();
        std::fs::copy(real, dir.join("cargo-binstall.exe")).unwrap();
        let zip = dir.join("asset.zip");
        let script = format!(
            "Compress-Archive -Path '{}' -DestinationPath '{}'",
            dir.join("cargo-binstall.exe").display(),
            zip.display()
        );
        let status = command("powershell.exe")
            .args(["-NoProfile", "-Command", &script])
            .status()
            .unwrap();
        assert!(status.success());
        std::fs::read(zip).unwrap()
    }

    #[test]
    fn the_bootstrap_installer_recovers_extracts_the_zip_and_installs_itself() {
        let work = TempDir::new().unwrap();
        let asset_dir = work.path().join("asset");
        std::fs::create_dir(&asset_dir).unwrap();
        let body = binstall_zip(&asset_dir);
        let stderr_path = work.path().join("stderr");
        let (url, _) = start_server(Reply::Status(504), Some(stderr_path.clone()), body);
        let base = url.trim_end_matches("/screencomp.tgz");
        let cargo_home = work.path().join("cargo-home");
        let output_stderr = std::fs::File::create(&stderr_path).unwrap();
        let status = command(GIT_BASH)
            .arg("scripts/install-cargo-binstall.sh")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env("CARGO_HOME", &cargo_home)
            .env("SCREENCOMP_BINSTALL_RELEASE_URL", base)
            .env("SCREENCOMP_DOWNLOAD_RETRY_BASE_MS", "20")
            .env("SCREENCOMP_DOWNLOAD_RETRY_CAP_MS", "80")
            .stderr(output_stderr)
            .status()
            .unwrap();
        let stderr = std::fs::read_to_string(&stderr_path).unwrap();
        assert!(status.success(), "{stderr}");
        assert!(stderr.contains("retrying in"), "{stderr}");
        let version = command(cargo_home.join("bin/cargo-binstall.exe"))
            .arg("-V")
            .output()
            .unwrap();
        assert!(version.status.success(), "{stderr}");
    }

    #[test]
    fn a_504_recovers_into_a_working_install() {
        let run = binstall(Reply::Status(504), true, "60");
        assert_eq!(run.code, Some(0), "{}", run.output);
        assert!(run.stderr.contains("retrying in"), "{}", run.output);
        let version = command(run.work.path().join("root/bin/screencomp.exe"))
            .arg("--version")
            .output()
            .unwrap();
        assert!(version.status.success(), "{}", run.output);
    }

    #[test]
    fn a_persistent_504_exhausts_its_attempts() {
        let run = binstall(Reply::Status(504), false, "60");
        assert_eq!(run.code, Some(94), "{}", run.output);
        assert_eq!(
            run.stderr.matches("retrying in").count(),
            3,
            "{}",
            run.output
        );
        assert!(
            run.stderr.contains("failed after 4 attempts"),
            "{}",
            run.output
        );
    }

    #[test]
    fn a_404_stops_after_one_attempt() {
        let run = binstall(Reply::Status(404), false, "60");
        assert_eq!(run.code, Some(94), "{}", run.output);
        assert!(!run.stderr.contains("retrying in"), "{}", run.output);
        assert!(run.stderr.contains("permanent error"), "{}", run.output);
    }

    #[test]
    fn a_hung_install_is_stopped_and_its_process_tree_dies() {
        let run = binstall(Reply::Hang, false, "2");
        assert_eq!(run.code, Some(124), "{}", run.output);
        assert!(run.stderr.contains("timed out after 2s"), "{}", run.output);
        assert!(run.elapsed < DEADLINE, "{:?}", run.elapsed);
        // Only a dead cargo-binstall.exe closes the hung connections.
        let opened = run.connections.opened.load(Ordering::SeqCst);
        assert!(opened > 0, "{}", run.output);
        let waiting = Instant::now();
        while run.connections.closed.load(Ordering::SeqCst) < opened {
            assert!(
                waiting.elapsed() < Duration::from_secs(10),
                "cargo-binstall.exe outlived its attempt: {}",
                run.output
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Drives the root action's real "Install screencomp" step against a local
/// server standing in for GitHub's release downloads and REST API.
#[cfg(unix)]
mod install_action {
    use std::collections::HashMap;
    use std::io::{Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::process::CommandExt as _;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use sha2::{Digest as _, Sha256};
    use tempfile::TempDir;

    use super::{action_step_script, command, path_str, repo_file};

    const TAG: &str = "v9.9.9";
    /// How long one install may run before its test fails, so an installer
    /// without request timeouts fails rather than hangs the suite.
    const INSTALL_DEADLINE: Duration = Duration::from_secs(60);
    /// The attempt limit the action ships with.
    const MAX_ATTEMPTS: usize = 8;
    /// The test backoff, in milliseconds: base 20 doubling to a cap of 80.
    const SCALED_DELAYS_MS: [u64; 7] = [20, 40, 80, 80, 80, 80, 80];
    /// The publication deadline, in seconds, of the tests that reach it. Every
    /// other test keeps the shipped 600, which `INSTALL_DEADLINE` precedes, so
    /// a slow runner never decides its outcome.
    const PUBLISH_WAIT_S: u64 = 3;

    fn shorten_publish_wait(cmd: &mut Command) {
        cmd.env(
            "SCREENCOMP_INSTALL_PUBLISH_WAIT",
            PUBLISH_WAIT_S.to_string(),
        );
    }

    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
    enum Op {
        Lookup,
        Archive,
        Checksum,
    }

    const OPS: [Op; 3] = [Op::Lookup, Op::Archive, Op::Checksum];

    #[derive(Clone, Copy, Debug)]
    enum Reply {
        Valid,
        Status(u16),
        /// Accept the request and never answer it, so the client times out.
        Hang,
        /// Read the request, then close the connection without answering.
        Drop,
        WrongChecksum,
        /// Promise more body than is sent, then close the connection.
        Truncated,
        /// A 200 lookup response that carries no tag.
        NoTag,
        /// A 200 lookup response that carries this tag.
        Tag(&'static str),
        /// A 200 lookup response with exactly this body.
        Raw(&'static str),
    }

    const TRANSIENT: [Reply; 4] = [
        Reply::Status(504),
        Reply::Hang,
        Reply::Drop,
        Reply::Truncated,
    ];

    #[derive(Clone, Debug)]
    struct Hit {
        op: Op,
        at: Instant,
        authorization: Option<String>,
        path: String,
    }

    type Plan = HashMap<Op, Vec<Reply>>;

    struct Server {
        url: String,
        hits: Arc<Mutex<Vec<Hit>>>,
    }

    /// A tar.gz of the real binary, built once per test process.
    fn archive() -> &'static [u8] {
        static ARCHIVE: OnceLock<Vec<u8>> = OnceLock::new();
        ARCHIVE.get_or_init(|| {
            let dir = TempDir::new().unwrap();
            std::fs::copy(
                env!("CARGO_BIN_EXE_screencomp"),
                dir.path().join("screencomp"),
            )
            .unwrap();
            let tar = dir.path().join("out.tar.gz");
            let status = command("tar")
                .arg("-czf")
                .arg(&tar)
                .arg("-C")
                .arg(dir.path())
                .arg("screencomp")
                .status()
                .unwrap();
            assert!(status.success());
            std::fs::read(tar).unwrap()
        })
    }

    fn read_request(stream: &mut TcpStream) -> String {
        let mut request = Vec::new();
        let mut buffer = [0_u8; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => request.extend_from_slice(&buffer[..read]),
            }
        }
        String::from_utf8_lossy(&request).into_owned()
    }

    fn respond(stream: &mut TcpStream, status: u16, body: &[u8]) {
        let head = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        // A client that gave up mid-response is not a server failure.
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body);
    }

    fn classify(path: &str) -> Option<Op> {
        if path.ends_with("/releases/latest") {
            Some(Op::Lookup)
        } else if path.ends_with(".tar.gz") {
            Some(Op::Archive)
        } else if path.ends_with(".sha256") {
            Some(Op::Checksum)
        } else {
            None
        }
    }

    fn valid_body(op: Op, path: &str) -> Vec<u8> {
        match op {
            // The release body carries an escaped decoy that must not be read
            // as the tag.
            Op::Lookup => format!(
                r#"{{"body":"see \"tag_name\": \"v0.0.1\"","tag_name":"{TAG}","draft":false}}"#
            )
            .into_bytes(),
            Op::Archive => archive().to_vec(),
            Op::Checksum => checksum_line(&format!("{:x}", Sha256::digest(archive())), path),
        }
    }

    /// A `sha256sum` line naming the archive the requested checksum belongs to.
    fn checksum_line(digest: &str, path: &str) -> Vec<u8> {
        let file = path.rsplit('/').next().unwrap();
        let stem = file.strip_suffix(".sha256").unwrap();
        format!("{digest}  {stem}.tar.gz\n").into_bytes()
    }

    fn serve(mut stream: TcpStream, plan: &Plan, hits: &Mutex<Vec<Hit>>) {
        let request = read_request(&mut stream);
        let path = request.split_whitespace().nth(1).unwrap_or("").to_owned();
        let Some(op) = classify(&path) else {
            respond(&mut stream, 400, b"unexpected path");
            return;
        };
        let authorization = request
            .lines()
            .find_map(|line| {
                line.strip_prefix("authorization: ")
                    .or(line.strip_prefix("Authorization: "))
            })
            .map(str::to_owned);
        let attempt = {
            let mut hits = hits.lock().unwrap();
            hits.push(Hit {
                op,
                at: Instant::now(),
                authorization,
                path: path.clone(),
            });
            hits.iter().filter(|hit| hit.op == op).count() - 1
        };
        let replies = plan.get(&op).map_or(&[Reply::Valid][..], Vec::as_slice);
        match replies[attempt.min(replies.len() - 1)] {
            Reply::Valid => respond(&mut stream, 200, &valid_body(op, &path)),
            Reply::Status(status) => respond(&mut stream, status, b"failure page"),
            Reply::Hang => {
                // Hold the connection until the client hits its timeout.
                let mut sink = [0_u8; 64];
                while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
            }
            Reply::Drop => drop(stream),
            Reply::WrongChecksum => {
                let body = checksum_line(&"0".repeat(64), &path);
                respond(&mut stream, 200, &body);
            }
            Reply::Truncated => {
                let head =
                    "HTTP/1.1 200 X\r\nContent-Length: 1024\r\nConnection: close\r\n\r\npartial";
                let _ = stream.write_all(head.as_bytes());
            }
            Reply::NoTag => respond(&mut stream, 200, b"{}"),
            Reply::Raw(body) => respond(&mut stream, 200, body.as_bytes()),
            Reply::Tag(tag) => {
                let body = format!(r#"{{"tag_name":"{tag}"}}"#);
                respond(&mut stream, 200, body.as_bytes());
            }
        }
    }

    fn start_server(plan: Plan) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(Mutex::new(Vec::new()));
        let plan = Arc::new(plan);
        let thread_hits = Arc::clone(&hits);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let plan = Arc::clone(&plan);
                let hits = Arc::clone(&thread_hits);
                std::thread::spawn(move || serve(stream, &plan, &hits));
            }
        });
        Server { url, hits }
    }

    struct Install {
        _work: TempDir,
        server_url: String,
        hits: Vec<Hit>,
        success: bool,
        stdout: String,
        stderr: String,
        elapsed: Duration,
        path_file: std::path::PathBuf,
        runner_temp: std::path::PathBuf,
        sleeps: Option<String>,
    }

    impl Install {
        fn attempts(&self, op: Op) -> Vec<Instant> {
            self.hits
                .iter()
                .filter(|hit| hit.op == op)
                .map(|hit| hit.at)
                .collect()
        }

        fn output(&self) -> String {
            format!("stdout:\n{}\nstderr:\n{}", self.stdout, self.stderr)
        }

        fn assert_nothing_installed(&self) {
            assert!(!self.path_file.exists(), "{}", self.output());
            assert!(
                !self.runner_temp.join("screencomp-bin/screencomp").exists(),
                "{}",
                self.output()
            );
        }

        /// What the failure message must name for `op`.
        fn expected_name_and_url(&self, op: Op) -> (String, String) {
            let url = &self.server_url;
            match op {
                Op::Lookup => (
                    "latest release of owner/repo".to_owned(),
                    format!("{url}/api/repos/owner/repo/releases/latest"),
                ),
                Op::Archive => (
                    format!("release archive screencomp-{TAG}-"),
                    format!("{url}/owner/repo/releases/download/{TAG}/screencomp-{TAG}-"),
                ),
                Op::Checksum => (
                    format!("release checksum screencomp-{TAG}-"),
                    format!("{url}/owner/repo/releases/download/{TAG}/screencomp-{TAG}-"),
                ),
            }
        }
    }

    #[derive(Clone, Copy)]
    enum Timing {
        /// Millisecond backoff and a two-second attempt timeout.
        Scaled,
        /// The shipped schedule, with `sleep` recording instead of waiting.
        ShippedWithRecordedSleep,
    }

    fn install(plan: Plan, version: &str, timing: Timing) -> Install {
        install_with(plan, version, timing, |_| {})
    }

    /// `install`, with `adjust` applied last to the installer's command.
    fn install_with(
        plan: Plan,
        version: &str,
        timing: Timing,
        adjust: impl FnOnce(&mut Command),
    ) -> Install {
        let server = start_server(plan);
        // Built before the installer starts: building it inside the first request
        // would count against that request's short client timeout.
        archive();
        let work = TempDir::new().unwrap();
        let runner_temp = work.path().join("runner");
        std::fs::create_dir(&runner_temp).unwrap();
        let path_file = work.path().join("github-path");
        let script = action_step_script(&repo_file("action.yml"), "Install screencomp");

        let mut cmd = command("bash");
        cmd.arg("-c")
            .arg(script)
            .current_dir(work.path())
            .env("SCREENCOMP_VERSION", version)
            .env("SCREENCOMP_METHOD", "download")
            .env("SCREENCOMP_REPO", "owner/repo")
            .env("SCREENCOMP_ACTION_PATH", work.path())
            .env("GH_TOKEN", "test-token")
            .env("RUNNER_TEMP", &runner_temp)
            .env("GITHUB_PATH", &path_file)
            .env("SCREENCOMP_INSTALL_GITHUB_URL", &server.url)
            .env(
                "SCREENCOMP_INSTALL_GITHUB_API_URL",
                format!("{}/api", server.url),
            );
        let sleep_log = work.path().join("sleeps");
        match timing {
            Timing::Scaled => {
                cmd.env("SCREENCOMP_INSTALL_ATTEMPT_TIMEOUT", "2")
                    .env("SCREENCOMP_INSTALL_RETRY_BASE_MS", "20")
                    .env("SCREENCOMP_INSTALL_RETRY_CAP_MS", "80");
            }
            Timing::ShippedWithRecordedSleep => {
                cmd.env(
                    "PATH",
                    path_recording_sleeps(work.path(), &sleep_log, &std::env::var("PATH").unwrap()),
                );
            }
        }

        adjust(&mut cmd);

        // Output goes to files, not pipes: a surviving curl would otherwise hold
        // the pipes open past the deadline.
        let stdout_path = work.path().join("stdout");
        let stderr_path = work.path().join("stderr");
        let (status, elapsed) = run_to_deadline(cmd, &stdout_path, &stderr_path);
        let hits = server.hits.lock().unwrap().clone();
        Install {
            sleeps: std::fs::read_to_string(&sleep_log).ok(),
            server_url: server.url,
            hits,
            success: status.success(),
            stdout: std::fs::read_to_string(&stdout_path).unwrap(),
            stderr: std::fs::read_to_string(&stderr_path).unwrap(),
            elapsed,
            path_file,
            runner_temp,
            _work: work,
        }
    }

    /// `path` with a `sleep` first on it that appends its argument to `log`
    /// and returns at once, so the shipped backoff runs without waiting.
    fn path_recording_sleeps(work: &Path, log: &Path, path: &str) -> String {
        path_with_sleep_stub(work, log, path, "")
    }

    /// `path_recording_sleeps`, but each sleep then really waits, by the
    /// `sleep` behind the stub's own first PATH entry.
    fn path_recording_real_sleeps(work: &Path, log: &Path, path: &str) -> String {
        path_with_sleep_stub(work, log, path, "PATH=\"${PATH#*:}\" exec sleep \"$1\"\n")
    }

    fn path_with_sleep_stub(work: &Path, log: &Path, path: &str, then: &str) -> String {
        let bin = work.join("bin");
        std::fs::create_dir(&bin).unwrap();
        let stub = bin.join("sleep");
        std::fs::write(
            &stub,
            format!("#!/bin/sh\necho \"$1\" >>'{}'\n{then}", path_str(log)),
        )
        .unwrap();
        let made_executable = command("chmod").arg("+x").arg(&stub).status().unwrap();
        assert!(made_executable.success());
        format!("{}:{path}", path_str(&bin))
    }

    /// The shipped backoff for seven consecutive retries: 2s doubling to a 30s cap.
    const SHIPPED_POLL_DELAYS: [&str; 7] = [
        "2.000", "4.000", "8.000", "16.000", "30.000", "30.000", "30.000",
    ];

    /// Run `cmd` with its output in the given files, killing it at the deadline.
    fn run_to_deadline(
        mut cmd: Command,
        stdout_path: &Path,
        stderr_path: &Path,
    ) -> (std::process::ExitStatus, Duration) {
        cmd.stdout(std::fs::File::create(stdout_path).unwrap())
            .stderr(std::fs::File::create(stderr_path).unwrap())
            .process_group(0);
        let started = Instant::now();
        let mut child = cmd.spawn().unwrap();
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return (status, started.elapsed());
            }
            if started.elapsed() > INSTALL_DEADLINE {
                let group = format!("-{}", child.id());
                let _ = command("kill").args(["-KILL", "--", &group]).status();
                let _ = child.wait();
                panic!(
                    "script had not exited by the {INSTALL_DEADLINE:?} deadline; stderr so far:\n{}",
                    std::fs::read_to_string(stderr_path).unwrap_or_default()
                );
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The tag-lookup path only runs for `latest`, so only it installs `latest`.
    fn version_for(op: Op) -> &'static str {
        if op == Op::Lookup { "latest" } else { TAG }
    }

    fn plan_for(op: Op, replies: Vec<Reply>) -> Plan {
        HashMap::from([(op, replies)])
    }

    /// A `curl` on the PATH that always exits with one code and logs each call,
    /// for transport failures a local server cannot provoke (DNS, TLS, proxy).
    struct CurlStub {
        dir: TempDir,
        log: PathBuf,
    }

    impl CurlStub {
        fn exiting_with(code: u8) -> Self {
            let dir = TempDir::new().unwrap();
            let log = dir.path().join("calls");
            let stub = dir.path().join("curl");
            std::fs::write(
                &stub,
                format!(
                    "#!/bin/sh\ncat >/dev/null\necho \"$*\" >>'{}'\nexit {code}\n",
                    path_str(&log)
                ),
            )
            .unwrap();
            let made_executable = command("chmod").arg("+x").arg(&stub).status().unwrap();
            assert!(made_executable.success());
            Self { dir, log }
        }

        fn install(&self) -> Install {
            self.install_adjusted(TAG, |_| {})
        }

        fn install_adjusted(&self, version: &str, adjust: impl FnOnce(&mut Command)) -> Install {
            let path = std::env::var("PATH").unwrap();
            let path = format!("{}:{path}", path_str(self.dir.path()));
            install_with(Plan::new(), version, Timing::Scaled, |cmd| {
                cmd.env("PATH", path);
                adjust(cmd);
            })
        }

        /// The argument list of each call, oldest first.
        fn calls(&self) -> Vec<String> {
            std::fs::read_to_string(&self.log)
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }
    }

    /// Run `check` for every operation and reply on its own thread: the
    /// timeout cases each spend whole seconds waiting.
    fn for_each_case(replies: &[Reply], check: impl Fn(Op, Reply) + Sync) {
        std::thread::scope(|scope| {
            for op in OPS {
                for &reply in replies {
                    let check = &check;
                    scope.spawn(move || check(op, reply));
                }
            }
        });
    }

    #[test]
    fn transient_failures_are_retried_until_a_valid_answer_installs_a_working_binary() {
        for_each_case(&TRANSIENT, |op, reply| {
            let run = install(
                plan_for(op, vec![reply, reply, Reply::Valid]),
                version_for(op),
                Timing::Scaled,
            );
            assert!(run.success, "{op:?}/{reply:?}: {}", run.output());
            assert_eq!(run.attempts(op).len(), 3, "{op:?}/{reply:?}");

            let bindir = std::fs::read_to_string(&run.path_file).unwrap();
            let binary = Path::new(bindir.trim()).join("screencomp");
            let version = command(&binary).arg("--version").output().unwrap();
            assert!(version.status.success(), "{op:?}/{reply:?}");
            assert!(
                String::from_utf8_lossy(&version.stdout).starts_with("screencomp "),
                "{op:?}/{reply:?}"
            );
        });
    }

    #[test]
    fn the_lookup_alone_carries_the_token() {
        let run = install(Plan::new(), "latest", Timing::Scaled);
        assert!(run.success, "{}", run.output());
        for hit in &run.hits {
            let expected = (hit.op == Op::Lookup).then(|| "Bearer test-token".to_owned());
            assert_eq!(hit.authorization, expected, "{:?}", hit.op);
        }
        assert!(!run.output().contains("test-token"), "{}", run.output());
    }

    #[test]
    fn persistent_transient_failure_stops_after_bounded_growing_attempts() {
        for_each_case(&TRANSIENT, |op, reply| {
            let run = install(plan_for(op, vec![reply]), version_for(op), Timing::Scaled);
            assert!(!run.success, "{op:?}/{reply:?}: {}", run.output());
            run.assert_nothing_installed();

            let attempts = run.attempts(op);
            assert_eq!(attempts.len(), MAX_ATTEMPTS, "{op:?}/{reply:?}");
            let backoff: u64 = SCALED_DELAYS_MS.iter().sum();
            let limit =
                Duration::from_millis(backoff) + Duration::from_secs(MAX_ATTEMPTS as u64 + 30);
            assert!(run.elapsed < limit, "{op:?}/{reply:?}: {:?}", run.elapsed);

            let (name, url) = run.expected_name_and_url(op);
            let failure = run.stderr.lines().last().unwrap();
            assert!(
                failure.contains(&format!("failed after {MAX_ATTEMPTS} attempts"))
                    && failure.contains(&name)
                    && failure.contains(&url),
                "{op:?}/{reply:?}: {failure}"
            );

            for (index, delay_ms) in SCALED_DELAYS_MS.iter().enumerate() {
                let gap = attempts[index + 1] - attempts[index];
                assert!(
                    gap >= Duration::from_millis(*delay_ms),
                    "{op:?}/{reply:?}: attempt gap {index} was {gap:?}"
                );
            }
            let announced: Vec<&str> = run
                .stderr
                .lines()
                .filter_map(|line| line.split_once("retrying in ")?.1.split_once('s'))
                .map(|(delay, _)| delay)
                .collect();
            assert_eq!(
                announced,
                [
                    "0.020", "0.040", "0.080", "0.080", "0.080", "0.080", "0.080"
                ],
                "{op:?}/{reply:?}"
            );
        });
    }

    #[test]
    fn the_shipped_schedule_doubles_to_its_cap_for_every_operation() {
        for op in OPS {
            let run = install(
                plan_for(op, vec![Reply::Status(503)]),
                version_for(op),
                Timing::ShippedWithRecordedSleep,
            );
            assert!(!run.success, "{op:?}: {}", run.output());
            assert_eq!(run.attempts(op).len(), MAX_ATTEMPTS, "{op:?}");
            let sleeps = run.sleeps.clone().unwrap_or_default();
            assert_eq!(
                sleeps.lines().collect::<Vec<_>>(),
                [
                    "2.000", "4.000", "8.000", "16.000", "30.000", "30.000", "30.000"
                ],
                "{op:?}"
            );
        }
    }

    #[test]
    fn a_missing_release_stops_after_one_attempt_and_names_what_is_missing() {
        let op = Op::Lookup;
        let run = install(
            plan_for(op, vec![Reply::Status(404)]),
            version_for(op),
            Timing::Scaled,
        );
        assert!(!run.success, "{}", run.output());
        run.assert_nothing_installed();
        assert_eq!(run.attempts(op).len(), 1);
        assert!(run.attempts(Op::Archive).is_empty());
        let (name, url) = run.expected_name_and_url(op);
        let failure = run.stderr.lines().last().unwrap();
        assert!(
            failure.contains(&name) && failure.contains(&url) && failure.contains("not found"),
            "{failure}"
        );
        assert!(!run.stderr.contains("retrying"), "{}", run.stderr);
    }

    fn not_uploaded_for(n: usize, last: Reply) -> Vec<Reply> {
        let mut replies = vec![Reply::Status(404); n];
        replies.push(last);
        replies
    }

    /// Every asset request asked for `TAG`, the version resolved at the start.
    fn assert_assets_kept_the_tag(hits: &[Hit], context: &str) {
        let assets: Vec<&Hit> = hits.iter().filter(|hit| hit.op != Op::Lookup).collect();
        assert!(!assets.is_empty(), "{context}");
        for hit in assets {
            assert!(
                hit.path
                    .contains(&format!("/releases/download/{TAG}/screencomp-{TAG}-")),
                "{context}: {}",
                hit.path
            );
        }
    }

    fn assert_runnable_install(binary: &Path, context: &str) {
        let version = command(binary).arg("--version").output().unwrap();
        assert!(version.status.success(), "{context}");
        assert!(
            String::from_utf8_lossy(&version.stdout).starts_with("screencomp "),
            "{context}"
        );
    }

    /// The failure of an asset still answering 404 at the deadline names the
    /// version and the asset, and comes near the configured deadline.
    fn assert_missing_at_deadline(
        success: bool,
        stderr: &str,
        elapsed: Duration,
        asset: &str,
        context: &str,
    ) {
        assert!(!success, "{context}: {stderr}");
        let failure = stderr.lines().last().unwrap();
        assert!(
            failure.contains(&format!("of release {TAG} is still not found (HTTP 404)"))
                && failure.contains(asset)
                && failure.contains(&format!("{PUBLISH_WAIT_S}s after the install started")),
            "{context}: {failure}"
        );
        // Whole-second clocks put the deadline within a second either side.
        let wait = Duration::from_secs(PUBLISH_WAIT_S);
        assert!(
            elapsed > wait - Duration::from_secs(1),
            "{context}: {elapsed:?}"
        );
        assert!(
            elapsed < wait + Duration::from_secs(3),
            "{context}: {elapsed:?}"
        );
    }

    #[test]
    fn assets_not_yet_uploaded_are_awaited_and_install_the_resolved_version() {
        let plan = HashMap::from([
            (Op::Archive, not_uploaded_for(4, Reply::Valid)),
            (Op::Checksum, not_uploaded_for(4, Reply::Valid)),
        ]);
        let run = install(plan, "latest", Timing::Scaled);
        assert!(run.success, "{}", run.output());
        assert_eq!(run.attempts(Op::Lookup).len(), 1, "{}", run.output());
        assert_eq!(run.attempts(Op::Archive).len(), 5, "{}", run.output());
        assert_eq!(run.attempts(Op::Checksum).len(), 5, "{}", run.output());
        assert_assets_kept_the_tag(&run.hits, "action");
        // The wait is reported once per asset, not per poll.
        assert_eq!(
            run.stderr.matches("is not uploaded yet (HTTP 404)").count(),
            2,
            "{}",
            run.stderr
        );
        assert!(
            run.stdout.contains(&format!("Installing screencomp {TAG}")),
            "{}",
            run.output()
        );
        let bindir = std::fs::read_to_string(&run.path_file).unwrap();
        assert_runnable_install(&Path::new(bindir.trim()).join("screencomp"), "action");
    }

    #[test]
    fn an_awaited_checksum_is_still_verified() {
        let run = install(
            plan_for(Op::Checksum, not_uploaded_for(2, Reply::WrongChecksum)),
            TAG,
            Timing::Scaled,
        );
        assert!(!run.success, "{}", run.output());
        assert!(run.stderr.contains("refusing to install"), "{}", run.stderr);
        assert_eq!(run.attempts(Op::Checksum).len(), 3);
        run.assert_nothing_installed();
    }

    #[test]
    fn polling_a_not_yet_uploaded_asset_backs_off_exponentially_to_the_cap() {
        let run = install(
            plan_for(Op::Archive, not_uploaded_for(7, Reply::Valid)),
            TAG,
            Timing::ShippedWithRecordedSleep,
        );
        assert!(run.success, "{}", run.output());
        let sleeps = run.sleeps.clone().unwrap_or_default();
        assert_eq!(
            sleeps.lines().collect::<Vec<_>>(),
            SHIPPED_POLL_DELAYS,
            "{}",
            run.output()
        );
    }

    /// A backoff base longer than the whole deadline: every poll's sleep must
    /// be cut to what is left of the deadline, so the last check falls on it.
    const CLAMP_WAIT_S: u64 = 2;
    const CLAMP_BASE_MS: &str = "5000";

    fn assert_sleeps_cut_to_the_deadline(
        success: bool,
        sleeps: &str,
        elapsed: Duration,
        context: &str,
    ) {
        assert!(!success, "{context}");
        let sleeps: Vec<f64> = sleeps.lines().map(|line| line.parse().unwrap()).collect();
        assert!(!sleeps.is_empty(), "{context}");
        for sleep in &sleeps {
            assert!(*sleep <= CLAMP_WAIT_S as f64, "{context}: {sleeps:?}");
        }
        // Uncut, the first sleep alone would run 5s.
        assert!(
            elapsed < Duration::from_secs(CLAMP_WAIT_S + 2),
            "{context}: {elapsed:?}"
        );
        assert!(
            elapsed > Duration::from_secs(CLAMP_WAIT_S - 1),
            "{context}: {elapsed:?}"
        );
    }

    #[test]
    fn a_poll_never_sleeps_past_the_deadline() {
        let stub = TempDir::new().unwrap();
        let log = stub.path().join("sleeps");
        let run = install_with(
            plan_for(Op::Archive, vec![Reply::Status(404)]),
            TAG,
            Timing::Scaled,
            |cmd| {
                cmd.env(
                    "PATH",
                    path_recording_real_sleeps(stub.path(), &log, &std::env::var("PATH").unwrap()),
                )
                .env("SCREENCOMP_INSTALL_PUBLISH_WAIT", CLAMP_WAIT_S.to_string())
                .env("SCREENCOMP_INSTALL_RETRY_BASE_MS", CLAMP_BASE_MS)
                .env("SCREENCOMP_INSTALL_RETRY_CAP_MS", "30000");
            },
        );
        let sleeps = std::fs::read_to_string(&log).unwrap_or_default();
        assert_sleeps_cut_to_the_deadline(run.success, &sleeps, run.elapsed, &run.output());
        assert!(
            run.stderr
                .lines()
                .last()
                .unwrap()
                .contains("is still not found (HTTP 404)"),
            "{}",
            run.stderr
        );
    }

    /// `n` transient 503s, each after a 404.
    fn interleaved_404_and_503(n: usize, last: Reply) -> Vec<Reply> {
        let mut replies = Vec::new();
        for _ in 0..n {
            replies.extend([Reply::Status(404), Reply::Status(503)]);
        }
        replies.push(last);
        replies
    }

    /// Polling a not-yet-uploaded asset spends none of the transient budget:
    /// one short of the limit in 503s still installs, however many 404s
    /// come between them, and the limit itself still fails.
    #[test]
    fn publication_polling_keeps_the_transient_attempt_budget() {
        let within = MAX_ATTEMPTS - 1;
        let run = install(
            plan_for(Op::Archive, interleaved_404_and_503(within, Reply::Valid)),
            TAG,
            Timing::Scaled,
        );
        assert!(run.success, "{}", run.output());
        assert_eq!(run.attempts(Op::Archive).len(), 2 * within + 1);

        let run = install(
            plan_for(
                Op::Archive,
                interleaved_404_and_503(MAX_ATTEMPTS, Reply::Valid),
            ),
            TAG,
            Timing::Scaled,
        );
        assert!(!run.success, "{}", run.output());
        run.assert_nothing_installed();
        assert_eq!(run.attempts(Op::Archive).len(), 2 * MAX_ATTEMPTS);
        let failure = run.stderr.lines().last().unwrap();
        assert!(
            failure.contains(&format!(
                "failed after {MAX_ATTEMPTS} attempts (last error: HTTP 503)"
            )),
            "{failure}"
        );
    }

    #[test]
    fn an_asset_still_missing_at_the_deadline_fails_naming_the_version_and_asset() {
        std::thread::scope(|scope| {
            for (op, suffix) in [(Op::Archive, ".tar.gz"), (Op::Checksum, ".sha256")] {
                scope.spawn(move || {
                    let run = install_with(
                        plan_for(op, vec![Reply::Status(404)]),
                        TAG,
                        Timing::Scaled,
                        shorten_publish_wait,
                    );
                    run.assert_nothing_installed();
                    let (name, url) = run.expected_name_and_url(op);
                    assert!(name.ends_with(&format!("screencomp-{TAG}-")), "{name}");
                    let failure = run.stderr.lines().last().unwrap_or_default();
                    assert!(
                        failure.contains(&name)
                            && failure.contains(&url)
                            && failure.contains(suffix),
                        "{op:?}: {failure}"
                    );
                    assert_missing_at_deadline(
                        run.success,
                        &run.stderr,
                        run.elapsed,
                        suffix,
                        &format!("{op:?}"),
                    );
                    assert!(run.attempts(op).len() > 2, "{op:?}");
                });
            }
        });
    }

    /// The installer spends most of a long deadline waiting for the archive;
    /// the checksum then gets only what is left of that same deadline.
    #[test]
    fn the_archive_and_checksum_share_one_deadline_from_the_install_start() {
        const WAIT_S: u64 = 8;
        const ARCHIVE_404S: usize = 8;
        let plan = HashMap::from([
            (Op::Archive, not_uploaded_for(ARCHIVE_404S, Reply::Valid)),
            (Op::Checksum, vec![Reply::Status(404)]),
        ]);
        let run = install_with(plan, TAG, Timing::Scaled, |cmd| {
            cmd.env("SCREENCOMP_INSTALL_PUBLISH_WAIT", WAIT_S.to_string())
                .env("SCREENCOMP_INSTALL_RETRY_BASE_MS", "500")
                .env("SCREENCOMP_INSTALL_RETRY_CAP_MS", "500");
        });
        assert!(!run.success, "{}", run.output());
        run.assert_nothing_installed();
        let archive = run.attempts(Op::Archive);
        let checksum = run.attempts(Op::Checksum);
        assert_eq!(archive.len(), ARCHIVE_404S + 1, "{}", run.output());
        let start = archive[0];
        // Eight half-second waits: the archive arrived half the deadline in.
        let archive_arrived = archive[ARCHIVE_404S] - start;
        assert!(
            archive_arrived >= Duration::from_secs(4),
            "{archive_arrived:?}"
        );
        assert!(checksum.len() > 1, "{}", run.output());
        // A deadline restarted for the checksum would run past 4s + 7s = 11s.
        let last_check = *checksum.last().unwrap() - start;
        assert!(
            last_check < Duration::from_secs(WAIT_S) + Duration::from_millis(1500),
            "{last_check:?}: {}",
            run.output()
        );
        assert!(
            last_check > Duration::from_secs(WAIT_S - 1),
            "{last_check:?}: {}",
            run.output()
        );
        assert!(
            run.stderr
                .lines()
                .last()
                .unwrap()
                .contains(&format!("{WAIT_S}s after the install started")),
            "{}",
            run.stderr
        );
    }

    /// How `scripts/install.sh` fetches: each reports a 404 its own way.
    #[derive(Clone, Copy, Debug)]
    enum Fetcher {
        Curl,
        /// Wget alone, on a PATH with no curl.
        Wget,
        /// `scripts/download.sh`, as this repository's workflows pass it.
        Repository,
    }

    const FETCHERS: [Fetcher; 3] = [Fetcher::Curl, Fetcher::Wget, Fetcher::Repository];

    /// A PATH holding every tool on this one except curl.
    fn path_without_curl(work: &Path) -> String {
        let bin = work.join("no-curl-bin");
        std::fs::create_dir(&bin).unwrap();
        let path = std::env::var_os("PATH").unwrap();
        for dir in std::env::split_paths(&path) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if entry.file_name() != "curl" {
                    // The first directory on the PATH to name a tool wins.
                    let _ = std::os::unix::fs::symlink(entry.path(), bin.join(entry.file_name()));
                }
            }
        }
        path_str(&bin).to_owned()
    }

    /// Runs `scripts/install.sh` under `sh` against the local server, installing
    /// into `<runner>/screencomp-bin` so `Install` reads it as the action's.
    fn install_script(
        plan: Plan,
        version: &str,
        fetcher: Fetcher,
        adjust: impl FnOnce(&mut Command),
    ) -> Install {
        let server = start_server(plan);
        archive();
        let work = TempDir::new().unwrap();
        let runner_temp = work.path().join("runner");
        std::fs::create_dir(&runner_temp).unwrap();
        let mut cmd = command("sh");
        cmd.arg(repo_path("scripts/install.sh"));
        if version != "latest" {
            cmd.args(["--version", version]);
        }
        cmd.arg("--to")
            .arg(runner_temp.join("screencomp-bin"))
            .current_dir(work.path())
            .env_remove("SCREENCOMP_INSTALL_DOWNLOADER")
            .env_remove("GITHUB_TOKEN")
            .env("SCREENCOMP_INSTALL_GITHUB_URL", &server.url)
            .env(
                "SCREENCOMP_INSTALL_GITHUB_API_URL",
                format!("{}/api", server.url),
            )
            .env("SCREENCOMP_INSTALL_RETRY_BASE_MS", "20")
            .env("SCREENCOMP_INSTALL_RETRY_CAP_MS", "80");
        match fetcher {
            Fetcher::Curl => {}
            Fetcher::Wget => {
                cmd.env("PATH", path_without_curl(work.path()));
            }
            Fetcher::Repository => {
                cmd.env(
                    "SCREENCOMP_INSTALL_DOWNLOADER",
                    repo_path("scripts/download.sh"),
                )
                .env("SCREENCOMP_DOWNLOAD_ATTEMPT_TIMEOUT", "2")
                .env("SCREENCOMP_DOWNLOAD_RETRY_BASE_MS", "20")
                .env("SCREENCOMP_DOWNLOAD_RETRY_CAP_MS", "80");
            }
        }
        adjust(&mut cmd);
        let stdout_path = work.path().join("stdout");
        let stderr_path = work.path().join("stderr");
        let (status, elapsed) = run_to_deadline(cmd, &stdout_path, &stderr_path);
        let hits = server.hits.lock().unwrap().clone();
        Install {
            sleeps: None,
            server_url: server.url,
            hits,
            success: status.success(),
            stdout: std::fs::read_to_string(&stdout_path).unwrap(),
            stderr: std::fs::read_to_string(&stderr_path).unwrap(),
            elapsed,
            // install.sh writes no GITHUB_PATH; this file never appears.
            path_file: work.path().join("github-path"),
            runner_temp,
            _work: work,
        }
    }

    fn repo_path(relative: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
    }

    /// Each fetcher's run waits out real deadlines, so they run concurrently to
    /// keep the suite's wall time to one wait.
    fn for_each_fetcher(check: impl Fn(Fetcher) + Sync) {
        std::thread::scope(|scope| {
            for fetcher in FETCHERS {
                let check = &check;
                scope.spawn(move || check(fetcher));
            }
        });
    }

    #[test]
    fn install_sh_awaits_assets_not_yet_uploaded_and_installs_the_resolved_version() {
        for_each_fetcher(|fetcher| {
            let context = format!("{fetcher:?}");
            let plan = HashMap::from([
                (Op::Archive, not_uploaded_for(3, Reply::Valid)),
                (Op::Checksum, not_uploaded_for(3, Reply::Valid)),
            ]);
            let run = install_script(plan, "latest", fetcher, |_| {});
            assert!(run.success, "{context}: {}", run.output());
            assert_eq!(run.attempts(Op::Lookup).len(), 1, "{context}");
            assert_eq!(run.attempts(Op::Archive).len(), 4, "{context}");
            assert_eq!(run.attempts(Op::Checksum).len(), 4, "{context}");
            assert_assets_kept_the_tag(&run.hits, &context);
            // The wait is silent: a delayed install prints what a prompt one
            // does, without the fetcher's own 404 output.
            assert!(!run.stderr.contains("404"), "{context}: {}", run.stderr);
            assert!(
                run.stderr.contains(&format!("installed screencomp {TAG}")),
                "{context}: {}",
                run.stderr
            );
            assert_runnable_install(&run.runner_temp.join("screencomp-bin/screencomp"), &context);
        });
    }

    #[test]
    fn install_sh_still_verifies_an_awaited_checksum() {
        let run = install_script(
            plan_for(Op::Checksum, not_uploaded_for(2, Reply::WrongChecksum)),
            TAG,
            Fetcher::Curl,
            |_| {},
        );
        assert!(!run.success, "{}", run.output());
        assert!(run.stderr.contains("checksum mismatch"), "{}", run.stderr);
        run.assert_nothing_installed();
    }

    #[test]
    fn install_sh_fails_naming_the_version_and_an_asset_still_missing_at_the_deadline() {
        for_each_fetcher(|fetcher| {
            for (op, suffix) in [(Op::Archive, ".tar.gz"), (Op::Checksum, ".sha256")] {
                let context = format!("{fetcher:?}/{op:?}");
                let run = install_script(
                    plan_for(op, vec![Reply::Status(404)]),
                    TAG,
                    fetcher,
                    shorten_publish_wait,
                );
                run.assert_nothing_installed();
                let kind = if op == Op::Archive {
                    "archive"
                } else {
                    "checksum"
                };
                let failure = run.stderr.lines().last().unwrap_or_default();
                assert!(
                    failure.contains(&format!("release {kind} screencomp-{TAG}-"))
                        && failure.contains(&format!("/releases/download/{TAG}/")),
                    "{context}: {failure}"
                );
                assert_missing_at_deadline(run.success, &run.stderr, run.elapsed, suffix, &context);
                assert!(run.attempts(op).len() > 2, "{context}");
            }
        });
    }

    #[test]
    fn install_sh_shares_one_deadline_between_the_archive_and_checksum() {
        const WAIT_S: u64 = 8;
        const ARCHIVE_404S: usize = 8;
        let plan = HashMap::from([
            (Op::Archive, not_uploaded_for(ARCHIVE_404S, Reply::Valid)),
            (Op::Checksum, vec![Reply::Status(404)]),
        ]);
        let run = install_script(plan, TAG, Fetcher::Curl, |cmd| {
            cmd.env("SCREENCOMP_INSTALL_PUBLISH_WAIT", WAIT_S.to_string())
                .env("SCREENCOMP_INSTALL_RETRY_BASE_MS", "500")
                .env("SCREENCOMP_INSTALL_RETRY_CAP_MS", "500");
        });
        assert!(!run.success, "{}", run.output());
        run.assert_nothing_installed();
        let archive = run.attempts(Op::Archive);
        let checksum = run.attempts(Op::Checksum);
        assert_eq!(archive.len(), ARCHIVE_404S + 1, "{}", run.output());
        let start = archive[0];
        let archive_arrived = archive[ARCHIVE_404S] - start;
        assert!(
            archive_arrived >= Duration::from_secs(4),
            "{archive_arrived:?}"
        );
        assert!(checksum.len() > 1, "{}", run.output());
        // A deadline restarted for the checksum would run past 4s + 7s = 11s.
        let last_check = *checksum.last().unwrap() - start;
        assert!(
            last_check < Duration::from_secs(WAIT_S) + Duration::from_millis(1500),
            "{last_check:?}: {}",
            run.output()
        );
        assert!(
            last_check > Duration::from_secs(WAIT_S - 1),
            "{last_check:?}: {}",
            run.output()
        );
        assert!(
            run.stderr
                .lines()
                .last()
                .unwrap()
                .contains(&format!("{WAIT_S}s after the install started")),
            "{}",
            run.stderr
        );
    }

    #[test]
    fn install_sh_polls_a_not_yet_uploaded_asset_with_exponential_capped_backoff() {
        for_each_fetcher(|fetcher| {
            let context = format!("{fetcher:?}");
            let stub = TempDir::new().unwrap();
            let log = stub.path().join("sleeps");
            let run = install_script(
                plan_for(Op::Checksum, not_uploaded_for(7, Reply::Valid)),
                TAG,
                fetcher,
                |cmd| {
                    // Keep the wget run's curl-free PATH behind the stub.
                    let base = cmd
                        .get_envs()
                        .find_map(|(key, value)| value.filter(|_| key == "PATH"))
                        .map_or_else(
                            || std::env::var("PATH").unwrap(),
                            |value| value.to_str().unwrap().to_owned(),
                        );
                    cmd.env("PATH", path_recording_sleeps(stub.path(), &log, &base))
                        .env("SCREENCOMP_INSTALL_RETRY_BASE_MS", "2000")
                        .env("SCREENCOMP_INSTALL_RETRY_CAP_MS", "30000");
                },
            );
            assert!(run.success, "{context}: {}", run.output());
            let sleeps = std::fs::read_to_string(&log).unwrap_or_default();
            let polls: Vec<&str> = sleeps.lines().collect();
            assert_eq!(polls, SHIPPED_POLL_DELAYS, "{context}: {}", run.output());
        });
    }

    #[test]
    fn install_sh_never_sleeps_past_the_deadline() {
        let stub = TempDir::new().unwrap();
        let log = stub.path().join("sleeps");
        let run = install_script(
            plan_for(Op::Archive, vec![Reply::Status(404)]),
            TAG,
            Fetcher::Curl,
            |cmd| {
                cmd.env(
                    "PATH",
                    path_recording_real_sleeps(stub.path(), &log, &std::env::var("PATH").unwrap()),
                )
                .env("SCREENCOMP_INSTALL_PUBLISH_WAIT", CLAMP_WAIT_S.to_string())
                .env("SCREENCOMP_INSTALL_RETRY_BASE_MS", CLAMP_BASE_MS)
                .env("SCREENCOMP_INSTALL_RETRY_CAP_MS", "30000");
            },
        );
        let sleeps = std::fs::read_to_string(&log).unwrap_or_default();
        assert_sleeps_cut_to_the_deadline(run.success, &sleeps, run.elapsed, &run.output());
        assert!(
            run.stderr
                .lines()
                .last()
                .unwrap()
                .contains("is still not found (HTTP 404)"),
            "{}",
            run.stderr
        );
    }

    /// A non-404 failure fetching an asset is not a pending upload: every
    /// fetcher stops at once and names the fix. One that polled instead would
    /// outlast `INSTALL_DEADLINE` and be killed.
    fn assert_stopped_without_waiting(run: &Install, context: &str) {
        assert!(!run.success, "{context}: {}", run.output());
        run.assert_nothing_installed();
        let failure = run.stderr.lines().last().unwrap_or_default();
        assert!(
            failure.contains("download failed: ")
                && failure.contains(&format!("/releases/download/{TAG}/screencomp-{TAG}-"))
                && failure.contains("fix the network or access problem printed above, then rerun"),
            "{context}: {failure}"
        );
    }

    #[test]
    fn install_sh_stops_at_once_on_an_asset_refused_with_another_status() {
        for_each_fetcher(|fetcher| {
            let context = format!("{fetcher:?}");
            let run = install_script(
                plan_for(Op::Archive, vec![Reply::Status(403)]),
                TAG,
                fetcher,
                |_| {},
            );
            assert_stopped_without_waiting(&run, &context);
            assert_eq!(run.attempts(Op::Archive).len(), 1, "{context}");
            assert!(run.stderr.contains("403"), "{context}: {}", run.stderr);
        });
    }

    /// wget exits 4 for a network failure, the code install.sh reserves for a
    /// 404, so a refused connection must still stop rather than poll.
    #[test]
    fn install_sh_stops_at_once_on_an_unreachable_asset_host() {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let unreachable = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        for_each_fetcher(|fetcher| {
            let context = format!("{fetcher:?}");
            let run = install_script(Plan::new(), TAG, fetcher, |cmd| {
                cmd.env("SCREENCOMP_INSTALL_GITHUB_URL", &unreachable);
            });
            assert_stopped_without_waiting(&run, &context);
            assert!(run.hits.is_empty(), "{context}");
        });
    }

    /// The shipped default of `${<name>:-<default>}` in `script`.
    fn shipped_default<'a>(script: &'a str, name: &str) -> &'a str {
        let marker = format!("${{{name}:-");
        let start = script
            .find(&marker)
            .unwrap_or_else(|| panic!("{name} unset"))
            + marker.len();
        let length = script[start..].find('}').unwrap();
        &script[start..start + length]
    }

    /// The suite shrinks these waits, so only this pins what consumers get:
    /// the action and install.sh poll a not-yet-uploaded asset alike.
    #[test]
    fn the_action_and_install_sh_share_one_publication_wait() {
        let action = action_step_script(&repo_file("action.yml"), "Install screencomp");
        let script = repo_file("scripts/install.sh");
        for (name, expected) in [
            ("SCREENCOMP_INSTALL_PUBLISH_WAIT", "600"),
            ("SCREENCOMP_INSTALL_RETRY_BASE_MS", "2000"),
            ("SCREENCOMP_INSTALL_RETRY_CAP_MS", "30000"),
        ] {
            assert_eq!(shipped_default(&action, name), expected, "action {name}");
            assert_eq!(
                shipped_default(&script, name),
                expected,
                "install.sh {name}"
            );
        }
    }

    #[test]
    fn install_sh_stops_at_once_on_a_missing_release() {
        let run = install_script(
            plan_for(Op::Lookup, vec![Reply::Status(404)]),
            "latest",
            Fetcher::Curl,
            |_| {},
        );
        assert!(!run.success, "{}", run.output());
        assert_eq!(run.attempts(Op::Lookup).len(), 1);
        assert!(run.attempts(Op::Archive).is_empty());
        assert!(
            run.stderr.contains("could not query the latest release"),
            "{}",
            run.stderr
        );
        assert!(!run.stderr.contains("retrying"), "{}", run.stderr);
    }

    #[test]
    fn install_sh_refuses_a_malformed_wait_setting_before_any_request() {
        for name in [
            "SCREENCOMP_INSTALL_PUBLISH_WAIT",
            "SCREENCOMP_INSTALL_RETRY_BASE_MS",
            "SCREENCOMP_INSTALL_RETRY_CAP_MS",
        ] {
            for value in ["0", "soon", "1.5", "9999999999"] {
                let run = install_script(Plan::new(), TAG, Fetcher::Curl, |cmd| {
                    cmd.env(name, value);
                });
                assert!(!run.success, "{name}={value}: {}", run.output());
                assert!(
                    run.stderr.contains(name) && run.stderr.contains(&format!("got '{value}'")),
                    "{name}={value}: {}",
                    run.stderr
                );
                assert!(run.hits.is_empty(), "{name}={value}");
            }
        }
    }

    #[test]
    fn a_forbidden_response_is_not_retried() {
        let run = install(
            plan_for(Op::Archive, vec![Reply::Status(403)]),
            TAG,
            Timing::Scaled,
        );
        assert!(!run.success, "{}", run.output());
        assert_eq!(run.attempts(Op::Archive).len(), 1);
        assert!(run.stderr.contains("failed (HTTP 403)"), "{}", run.stderr);
    }

    #[test]
    fn an_archive_with_a_mismatched_checksum_is_refused() {
        let run = install(
            plan_for(Op::Checksum, vec![Reply::WrongChecksum]),
            TAG,
            Timing::Scaled,
        );
        assert!(!run.success, "{}", run.output());
        assert!(run.stderr.contains("refusing to install"), "{}", run.stderr);
        assert_eq!(run.attempts(Op::Checksum).len(), 1);
        run.assert_nothing_installed();
    }

    #[test]
    fn a_lookup_without_a_tag_fails_with_a_clear_message() {
        let run = install(
            plan_for(Op::Lookup, vec![Reply::NoTag]),
            "latest",
            Timing::Scaled,
        );
        assert!(!run.success, "{}", run.output());
        assert!(run.stderr.contains("has no tag_name"), "{}", run.stderr);
        assert!(run.attempts(Op::Archive).is_empty());
    }

    #[test]
    fn a_lookup_with_an_unsafe_tag_is_refused_before_any_download() {
        for tag in ["../../evil", "v1/x", "-v1", "v1 x"] {
            let run = install(
                plan_for(Op::Lookup, vec![Reply::Tag(tag)]),
                "latest",
                Timing::Scaled,
            );
            assert!(!run.success, "{tag}: {}", run.output());
            assert!(
                run.stderr.contains(&format!("invalid tag '{tag}'")),
                "{tag}: {}",
                run.stderr
            );
            assert!(run.attempts(Op::Archive).is_empty(), "{tag}");
            run.assert_nothing_installed();
        }
    }

    #[test]
    fn sampled_408_429_and_5xx_statuses_are_retried() {
        let statuses = [408, 429, 500, 502].map(Reply::Status);
        for_each_case(&statuses, |op, reply| {
            let run = install(
                plan_for(op, vec![reply, Reply::Valid]),
                version_for(op),
                Timing::Scaled,
            );
            assert!(run.success, "{op:?}/{reply:?}: {}", run.output());
            assert_eq!(run.attempts(op).len(), 2, "{op:?}/{reply:?}");
        });
    }

    #[test]
    fn a_refused_connection_is_retried_until_the_attempts_run_out() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let closed = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let run = install_with(Plan::new(), TAG, Timing::Scaled, |cmd| {
            cmd.env("SCREENCOMP_INSTALL_GITHUB_URL", &closed);
        });
        assert!(!run.success, "{}", run.output());
        run.assert_nothing_installed();
        let expected = format!("failed after {MAX_ATTEMPTS} attempts (last error: curl exit 7)");
        assert!(run.stderr.contains(&expected), "{}", run.stderr);
    }

    #[test]
    fn transport_failures_only_a_stub_can_provoke_are_retried() {
        // Proxy and DNS resolution, HTTP/2 framing and stream, TLS handshake, send.
        for code in [5, 6, 16, 35, 55, 56, 92] {
            let stub = CurlStub::exiting_with(code);
            let run = stub.install();
            assert!(!run.success, "exit {code}: {}", run.output());
            assert_eq!(stub.calls().len(), MAX_ATTEMPTS, "exit {code}");
            let expected =
                format!("failed after {MAX_ATTEMPTS} attempts (last error: curl exit {code})");
            assert!(run.stderr.contains(&expected), "{}", run.stderr);
        }
    }

    #[test]
    fn an_untrusted_certificate_is_not_retried() {
        let stub = CurlStub::exiting_with(60);
        let run = stub.install();
        assert!(!run.success, "{}", run.output());
        assert_eq!(stub.calls().len(), 1);
        assert!(
            run.stderr.contains("failed (curl exit 60)"),
            "{}",
            run.stderr
        );
        assert!(!run.stderr.contains("retrying"), "{}", run.stderr);
    }

    #[test]
    fn a_permanent_curl_failure_stops_at_once_and_names_the_exit_code() {
        let stub = CurlStub::exiting_with(1);
        let run = stub.install();
        assert!(!run.success, "{}", run.output());
        run.assert_nothing_installed();
        assert_eq!(stub.calls().len(), 1, "{}", run.output());
        let failure = run.stderr.lines().last().unwrap();
        assert!(
            failure.contains("failed (curl exit 1)") && failure.contains(&run.server_url),
            "{failure}"
        );
        assert!(!run.stderr.contains("retrying"), "{}", run.stderr);
    }

    #[test]
    fn a_base_url_that_is_not_http_is_refused_before_curl_runs() {
        for variable in [
            "SCREENCOMP_INSTALL_GITHUB_URL",
            "SCREENCOMP_INSTALL_GITHUB_API_URL",
        ] {
            let stub = CurlStub::exiting_with(1);
            let run = stub.install_adjusted("latest", |cmd| {
                cmd.env(variable, "file:///etc/passwd");
            });
            assert!(!run.success, "{variable}: {}", run.output());
            assert!(stub.calls().is_empty(), "{variable}: {:?}", stub.calls());
            assert!(
                run.stderr.contains("expected an http(s) base URL"),
                "{variable}: {}",
                run.output()
            );
        }
    }

    #[test]
    fn a_lookup_without_a_token_goes_unauthenticated() {
        let run = install_with(Plan::new(), "latest", Timing::Scaled, |cmd| {
            cmd.env_remove("GH_TOKEN");
        });
        assert!(run.success, "{}", run.output());
        assert!(!run.attempts(Op::Lookup).is_empty());
        assert!(run.hits.iter().all(|hit| hit.authorization.is_none()));
    }

    #[test]
    fn a_malformed_timing_setting_stops_before_any_request() {
        for name in [
            "SCREENCOMP_INSTALL_ATTEMPT_TIMEOUT",
            "SCREENCOMP_INSTALL_RETRY_BASE_MS",
            "SCREENCOMP_INSTALL_RETRY_CAP_MS",
            "SCREENCOMP_INSTALL_PUBLISH_WAIT",
        ] {
            for value in ["0", "-1", "soon", "1.5", "99999999999"] {
                let run = install_with(Plan::new(), TAG, Timing::Scaled, |cmd| {
                    cmd.env(name, value);
                });
                assert!(!run.success, "{name}={value}: {}", run.output());
                assert!(
                    run.stderr.contains(name) && run.stderr.contains(&format!("got '{value}'")),
                    "{name}={value}: {}",
                    run.stderr
                );
                assert!(run.hits.is_empty(), "{name}={value}");
                run.assert_nothing_installed();
            }
        }
    }

    #[test]
    fn a_token_with_config_metacharacters_reaches_the_server_verbatim() {
        let token = r#"a"b\c"#;
        let run = install_with(Plan::new(), "latest", Timing::Scaled, |cmd| {
            cmd.env("GH_TOKEN", token);
        });
        assert!(run.success, "{}", run.output());
        let lookup = run.hits.iter().find(|hit| hit.op == Op::Lookup).unwrap();
        assert_eq!(
            lookup.authorization.as_deref().map(str::trim_end),
            Some(format!("Bearer {token}").as_str())
        );
    }

    #[test]
    fn a_token_with_a_newline_is_refused_before_any_request() {
        let run = install_with(Plan::new(), "latest", Timing::Scaled, |cmd| {
            cmd.env("GH_TOKEN", "abc\nurl = \"http://elsewhere\"");
        });
        assert!(!run.success, "{}", run.output());
        assert!(run.hits.is_empty());
        assert!(
            run.stderr.contains("without control characters"),
            "{}",
            run.stderr
        );
        run.assert_nothing_installed();
    }

    /// Asserted on curl's arguments: a connection that never completes needs an
    /// unroutable address, which an offline suite cannot rely on.
    #[test]
    fn every_attempt_bounds_its_connection_and_total_time() {
        let stub = CurlStub::exiting_with(28);
        let run = stub.install();
        assert!(!run.success, "{}", run.output());
        let calls = stub.calls();
        assert_eq!(calls.len(), MAX_ATTEMPTS);
        for call in calls {
            assert!(
                call.contains("--connect-timeout 10") && call.contains("--max-time 2"),
                "{call}"
            );
        }
    }

    /// The install of a `latest` whose lookup answers with exactly `body`.
    fn install_latest_answering(body: &'static str) -> Install {
        install(
            plan_for(Op::Lookup, vec![Reply::Raw(body)]),
            "latest",
            Timing::Scaled,
        )
    }

    fn assert_lookup_refused(body: &str, run: &Install, expected: &str) {
        assert!(!run.success, "{body}: {}", run.output());
        let failure = run.stderr.lines().last().unwrap_or_default();
        assert!(
            failure.contains(expected)
                && failure.contains("latest release of owner/repo")
                && failure.contains("/api/repos/owner/repo/releases/latest"),
            "{body}: {failure}"
        );
        assert_eq!(run.attempts(Op::Lookup).len(), 1, "{body}");
        assert!(run.attempts(Op::Archive).is_empty(), "{body}");
        run.assert_nothing_installed();
    }

    #[test]
    fn a_malformed_release_response_is_refused_before_any_download() {
        for body in [
            r#"{"tag_name":"v9.9.9""#,
            r#"{"tag_name":"v9.9.9"} trailing"#,
            r#"{"tag_name":"v9.9.9",}"#,
            r#"{"tag_name":"v9.9.9","x":01}"#,
            r#"{"tag_name":"v9.9.9","x":1.}"#,
            r#"{"tag_name":"v9.9.9","x":"\q"}"#,
            r#"{"tag_name":"v9.9.9","x":"\u12"}"#,
            "{\"tag_name\":\"v9.9.9\",\"x\":\"a\nb\"}",
            r#"{"x":truex,"tag_name":"v9.9.9"}"#,
            r#"{"a":[1,],"tag_name":"v9.9.9"}"#,
            r#"{"a":{"b"},"tag_name":"v9.9.9"}"#,
            r#"[{"tag_name":"v9.9.9"}]"#,
        ] {
            let run = install_latest_answering(body);
            assert_lookup_refused(body, &run, "is not a valid JSON object");
        }
    }

    #[test]
    fn a_tag_name_only_in_a_nested_value_is_not_the_release_tag() {
        for body in [
            r#"{"release":{"tag_name":"v9.9.9"}}"#,
            r#"{"assets":[{"tag_name":"v9.9.9"}]}"#,
            r#"{"body":"\"tag_name\":\"v9.9.9\""}"#,
        ] {
            let run = install_latest_answering(body);
            assert_lookup_refused(body, &run, "has no tag_name");
        }
    }

    #[test]
    fn a_duplicate_top_level_tag_name_is_refused() {
        for body in [
            r#"{"tag_name":"v9.9.9","tag_name":"v9.9.9"}"#,
            r#"{"tag_name":"v9.9.9","x":{},"tag\u005fname":"v0.0.1"}"#,
        ] {
            let run = install_latest_answering(body);
            assert_lookup_refused(body, &run, "has more than one tag_name");
        }
    }

    #[test]
    fn a_non_string_tag_name_is_refused() {
        for body in [
            r#"{"tag_name":9}"#,
            r#"{"tag_name":null}"#,
            r#"{"tag_name":["v9.9.9"]}"#,
        ] {
            let run = install_latest_answering(body);
            assert_lookup_refused(body, &run, "has a non-string tag_name");
        }
    }

    #[test]
    fn a_tag_that_decodes_to_something_unsafe_is_refused() {
        for (body, decoded) in [
            (r#"{"tag_name":"..\u002fevil"}"#, "../evil"),
            (r#"{"tag_name":"v9.9.9\n"}"#, "v9.9.9\n"),
        ] {
            let run = install_latest_answering(body);
            assert!(!run.success, "{body}: {}", run.output());
            assert!(
                run.stderr.contains(&format!("invalid tag '{decoded}'")),
                "{body}: {}",
                run.stderr
            );
            assert!(run.attempts(Op::Archive).is_empty(), "{body}");
            run.assert_nothing_installed();
        }
    }

    #[test]
    fn the_top_level_tag_is_read_past_nesting_escapes_and_formatting() {
        for body in [
            r#"{"tag\u005fname":"v9\u002e9\u002e9"}"#,
            r#"{"author":{"tag_name":"v0.0.1"},"assets":[{"tag_name":"v0.0.2"}],"tag_name":"v9.9.9"}"#,
            "{\n  \"id\" : -1.5e+3 ,\r\n\t\"ok\" : true , \"no\" : false , \"nil\" : null ,\n  \"empty\" : { } , \"list\" : [ ] , \"zero\" : 0 ,\n  \"body\" : \"h\u{e9}llo \\\" \\\\ \\/ \\b \\f \\n \\r \\t \\u00E9\" ,\n  \"tag_name\" : \"v9.9.9\"\n}\n",
        ] {
            let run = install_latest_answering(body);
            assert!(run.success, "{body}: {}", run.output());
            let archive = run.hits.iter().filter(|hit| hit.op == Op::Archive).count();
            assert_eq!(archive, 1, "{body}");
            assert!(
                run.stdout
                    .contains(&format!("Installing screencomp {TAG} ")),
                "{body}"
            );
        }
    }

    #[test]
    fn nesting_is_accepted_up_to_its_limit_and_refused_beyond_it() {
        let nested = |arrays: usize| -> &'static str {
            let body = format!(
                r#"{{"x":{}{},"tag_name":"{TAG}"}}"#,
                "[".repeat(arrays),
                "]".repeat(arrays)
            );
            Box::leak(body.into_boxed_str())
        };
        let within = install_latest_answering(nested(63));
        assert!(within.success, "{}", within.output());
        let body = nested(64);
        let beyond = install_latest_answering(body);
        assert_lookup_refused(body, &beyond, "is not a valid JSON object");
    }

    #[test]
    fn the_shipped_attempt_timeout_is_sixty_seconds() {
        let stub = CurlStub::exiting_with(28);
        let run = stub.install_adjusted(TAG, |cmd| {
            cmd.env_remove("SCREENCOMP_INSTALL_ATTEMPT_TIMEOUT");
        });
        assert!(!run.success, "{}", run.output());
        let calls = stub.calls();
        assert_eq!(calls.len(), MAX_ATTEMPTS);
        assert!(
            calls.iter().all(|call| call.contains("--max-time 60")),
            "{calls:?}"
        );
    }

    #[test]
    fn the_token_stays_out_of_curls_arguments() {
        let stub = CurlStub::exiting_with(28);
        let run = stub.install_adjusted("latest", |_| {});
        assert!(!run.success, "{}", run.output());
        let calls = stub.calls();
        assert_eq!(calls.len(), MAX_ATTEMPTS);
        assert!(
            calls.iter().all(|call| !call.contains("test-token")),
            "{calls:?}"
        );
    }

    #[test]
    fn an_awk_that_cannot_run_is_reported_with_its_exit_code() {
        let dir = TempDir::new().unwrap();
        let awk = dir.path().join("awk");
        std::fs::write(&awk, "#!/bin/sh\nexit 2\n").unwrap();
        let made_executable = command("chmod").arg("+x").arg(&awk).status().unwrap();
        assert!(made_executable.success());
        let path = format!(
            "{}:{}",
            path_str(dir.path()),
            std::env::var("PATH").unwrap()
        );
        let run = install_with(Plan::new(), "latest", Timing::Scaled, |cmd| {
            cmd.env("PATH", path);
        });
        assert_lookup_refused("awk stand-in", &run, "could not be parsed (awk exit 2)");
    }

    /// The three scripts that unpack a Windows zip, on a host standing in for a
    /// Git Bash that ships no `unzip` (actions/runner-images#15504). Windows' real
    /// `tar.exe` runs in `binstall_on_windows` and the release packaging suite.
    #[cfg(target_os = "linux")]
    mod windows_zip_without_unzip {
        use super::*;

        const INSTALLED: &str = "tool ran after extraction";

        #[derive(Clone, Copy, Debug)]
        enum Site {
            InstallScript,
            InstallAction,
            BinstallBootstrap,
        }

        const SITES: [Site; 3] = [
            Site::InstallScript,
            Site::InstallAction,
            Site::BinstallBootstrap,
        ];

        struct Run {
            success: bool,
            stdout: String,
            stderr: String,
            work: TempDir,
        }

        impl Run {
            fn output(&self) -> String {
                format!("stdout:\n{}\nstderr:\n{}", self.stdout, self.stderr)
            }
        }

        fn write_executable(path: &Path, script: &str) {
            std::fs::write(path, script).unwrap();
            let status = command("chmod").arg("+x").arg(path).status().unwrap();
            assert!(status.success());
        }

        /// What the release serves. Windows runs `tool` as `tool.exe`, which this
        /// host does not, so the archive holds each tool under the name run here.
        fn archive_of_tools(work: &Path) -> Vec<u8> {
            let files = work.join("files");
            std::fs::create_dir(&files).unwrap();
            let tools = ["screencomp", "screencomp.exe", "cargo-binstall"];
            for tool in tools {
                let script = format!("#!/bin/sh\necho '{INSTALLED}'\n");
                write_executable(&files.join(tool), &script);
            }
            let archive = work.join("served");
            let status = command("tar")
                .arg("-cf")
                .arg(&archive)
                .arg("-C")
                .arg(&files)
                .args(tools)
                .status()
                .unwrap();
            assert!(status.success());
            std::fs::read(archive).unwrap()
        }

        fn serve_release(body: Vec<u8>) -> String {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let request = read_request(&mut stream);
                    let path = request.split_whitespace().nth(1).unwrap_or("");
                    let file = path.rsplit('/').next().unwrap();
                    if let Some(stem) = file.strip_suffix(".sha256") {
                        let digest = Sha256::digest(&body);
                        let line = format!("{digest:x}  {stem}.zip\n");
                        respond(&mut stream, 200, line.as_bytes());
                    } else if file.ends_with("-x86_64-pc-windows-msvc.zip") {
                        respond(&mut stream, 200, &body);
                    } else {
                        respond(&mut stream, 404, b"unexpected path");
                    }
                }
            });
            url
        }

        /// This host's PATH without `unzip`, under a Windows `uname` and `cygpath`.
        fn windows_path(work: &Path, tar_exe: &str) -> PathBuf {
            let bin = work.join("bin");
            let system32 = work.join("System32");
            std::fs::create_dir(&bin).unwrap();
            std::fs::create_dir(&system32).unwrap();
            write_executable(
                &bin.join("uname"),
                "#!/bin/sh\n[ \"$1\" = -m ] && echo x86_64 || echo MINGW64_NT-10.0-26100\n",
            );
            write_executable(
                &bin.join("cygpath"),
                &format!(
                    "#!/bin/sh\ncase \"$1\" in\n-S) echo '{}' ;;\n-w) printf 'C:%s\\n' \"$2\" | tr / '\\\\' ;;\n*) exit 1 ;;\nesac\n",
                    path_str(&system32)
                ),
            );
            write_executable(&system32.join("tar.exe"), tar_exe);
            let path = std::env::var_os("PATH").unwrap();
            for dir in std::env::split_paths(&path) {
                for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                    if entry.file_name() != "unzip" {
                        // The first directory on the PATH to name a tool wins.
                        let _ =
                            std::os::unix::fs::symlink(entry.path(), bin.join(entry.file_name()));
                    }
                }
            }
            bin
        }

        fn run_site(site: Site, tar_exe: &str) -> Run {
            let work = TempDir::new().unwrap();
            let url = serve_release(archive_of_tools(work.path()));
            let mut cmd = command("bash");
            match site {
                Site::InstallScript => {
                    cmd.args(["scripts/install.sh", "--version", TAG, "--to"])
                        .arg(work.path().join("installed"))
                        .env("SCREENCOMP_INSTALL_GITHUB_URL", &url);
                }
                Site::InstallAction => {
                    let script = action_step_script(&repo_file("action.yml"), "Install screencomp");
                    cmd.arg("-c")
                        .arg(script)
                        .env("SCREENCOMP_VERSION", TAG)
                        .env("SCREENCOMP_METHOD", "download")
                        .env("SCREENCOMP_REPO", "owner/repo")
                        .env("SCREENCOMP_ACTION_PATH", env!("CARGO_MANIFEST_DIR"))
                        .env("GH_TOKEN", "test-token")
                        .env("RUNNER_TEMP", work.path())
                        .env("GITHUB_PATH", work.path().join("github-path"))
                        .env("SCREENCOMP_INSTALL_GITHUB_URL", &url);
                }
                Site::BinstallBootstrap => {
                    cmd.arg("scripts/install-cargo-binstall.sh")
                        .env("SCREENCOMP_BINSTALL_RELEASE_URL", &url);
                }
            }
            cmd.current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("PATH", windows_path(work.path(), tar_exe));
            let stdout_path = work.path().join("stdout");
            let stderr_path = work.path().join("stderr");
            let (status, _) = run_to_deadline(cmd, &stdout_path, &stderr_path);
            Run {
                success: status.success(),
                stdout: std::fs::read_to_string(stdout_path).unwrap(),
                stderr: std::fs::read_to_string(stderr_path).unwrap(),
                work,
            }
        }

        #[test]
        fn the_system_tar_extracts_the_archive_and_the_tool_runs() {
            // Takes Windows paths only, as tar.exe does.
            let tar_exe = r#"#!/bin/sh
[ "$1" = -xf ] && [ "$3" = -C ] || exit 2
case "$2$4" in C:*C:*) ;; *) echo "not Windows paths: $2 $4" >&2; exit 2 ;; esac
unix() { printf '%s\n' "${1#C:}" | tr '\\' /; }
exec tar -xf "$(unix "$2")" -C "$(unix "$4")"
"#;
            for site in SITES {
                let run = run_site(site, tar_exe);
                assert!(run.success, "{site:?}: {}", run.output());
                let ran = match site {
                    Site::InstallScript => {
                        let installed = run.work.path().join("installed/screencomp.exe");
                        let output = command(installed).output().unwrap();
                        String::from_utf8(output.stdout).unwrap()
                    }
                    Site::InstallAction | Site::BinstallBootstrap => run.stdout.clone(),
                };
                assert!(ran.contains(INSTALLED), "{site:?}: {}", run.output());
            }
        }

        #[test]
        fn a_failing_system_tar_stops_the_install_with_its_error() {
            let tar_exe = "#!/bin/sh\necho 'tar.exe: damaged archive' >&2\nexit 1\n";
            for site in SITES {
                let run = run_site(site, tar_exe);
                assert!(!run.success, "{site:?}: {}", run.output());
                assert!(
                    run.stderr.contains("tar.exe: damaged archive"),
                    "{site:?}: {}",
                    run.output()
                );
                assert!(!run.stdout.contains(INSTALLED), "{site:?}");
                match site {
                    Site::InstallScript => {
                        assert!(
                            run.stderr.contains("or install 'unzip'"),
                            "{}",
                            run.output()
                        );
                        assert!(!run.work.path().join("installed").exists());
                    }
                    Site::InstallAction => {
                        assert!(!run.work.path().join("github-path").exists());
                    }
                    Site::BinstallBootstrap => {
                        assert!(
                            run.stderr.contains("could not extract cargo-binstall-"),
                            "{}",
                            run.output()
                        );
                    }
                }
            }
        }
    }

    /// the repository's download scripts, invoked from the repository
    /// root exactly as the workflows and recipes invoke them.
    mod repo_tooling {
        use super::*;
        use crate::{check_binstall, min_binstall_version, require_binstall};

        const TOOL_PATH: &str = "/tool.tar.gz";

        struct Run {
            _work: TempDir,
            dest: PathBuf,
            hits: Vec<Hit>,
            url: String,
            success: bool,
            code: Option<i32>,
            stderr: String,
            elapsed: Duration,
            sleeps: Vec<String>,
        }

        /// A PATH whose `sleep` records its argument instead of waiting.
        fn recording_sleep(work: &Path) -> (String, PathBuf) {
            let bin = work.join("bin");
            std::fs::create_dir(&bin).unwrap();
            let log = work.join("sleeps");
            let stub = bin.join("sleep");
            std::fs::write(
                &stub,
                format!("#!/bin/sh\necho \"$1\" >>'{}'\n", path_str(&log)),
            )
            .unwrap();
            assert!(
                command("chmod")
                    .arg("+x")
                    .arg(&stub)
                    .status()
                    .unwrap()
                    .success()
            );
            let path = std::env::var("PATH").unwrap();
            (format!("{}:{path}", path_str(&bin)), log)
        }

        fn download(replies: Vec<Reply>, timing: Timing) -> Run {
            archive();
            let server = start_server(plan_for(Op::Archive, replies));
            let work = TempDir::new().unwrap();
            let dest = work.path().join("tool.tar.gz");
            let url = format!("{}{TOOL_PATH}", server.url);
            let mut cmd = command("bash");
            cmd.arg("scripts/download.sh")
                .arg(&url)
                .arg(&dest)
                .current_dir(env!("CARGO_MANIFEST_DIR"));
            let mut sleep_log = None;
            match timing {
                Timing::Scaled => {
                    cmd.env("SCREENCOMP_DOWNLOAD_ATTEMPT_TIMEOUT", "2")
                        .env("SCREENCOMP_DOWNLOAD_RETRY_BASE_MS", "20")
                        .env("SCREENCOMP_DOWNLOAD_RETRY_CAP_MS", "80");
                }
                Timing::ShippedWithRecordedSleep => {
                    let (path, log) = recording_sleep(work.path());
                    cmd.env("PATH", path);
                    sleep_log = Some(log);
                }
            }
            let stdout_path = work.path().join("stdout");
            let stderr_path = work.path().join("stderr");
            let (status, elapsed) = run_to_deadline(cmd, &stdout_path, &stderr_path);
            let hits = server.hits.lock().unwrap().clone();
            Run {
                dest,
                hits,
                url,
                success: status.success(),
                code: status.code(),
                stderr: std::fs::read_to_string(&stderr_path).unwrap(),
                elapsed,
                sleeps: sleep_log
                    .and_then(|log| std::fs::read_to_string(log).ok())
                    .unwrap_or_default()
                    .lines()
                    .map(str::to_owned)
                    .collect(),
                _work: work,
            }
        }

        fn assert_no_files_left(run: &Run) {
            let dir = run.dest.parent().unwrap();
            let leftovers: Vec<_> = std::fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with("tool.tar.gz"))
                .collect();
            assert!(leftovers.is_empty(), "{leftovers:?}: {}", run.stderr);
        }

        fn for_each_transient(check: impl Fn(Reply) + Sync) {
            std::thread::scope(|scope| {
                for reply in TRANSIENT {
                    let check = &check;
                    scope.spawn(move || check(reply));
                }
            });
        }

        #[test]
        fn a_transient_failure_recovers_into_a_file_that_extracts() {
            for_each_transient(|reply| {
                let run = download(vec![reply, reply, Reply::Valid], Timing::Scaled);
                assert!(run.success, "{reply:?}: {}", run.stderr);
                assert_eq!(run.hits.len(), 3, "{reply:?}");
                let out = run.dest.parent().unwrap().join("out");
                std::fs::create_dir(&out).unwrap();
                let extracted = command("tar")
                    .arg("-xzf")
                    .arg(&run.dest)
                    .arg("-C")
                    .arg(&out)
                    .status()
                    .unwrap();
                assert!(extracted.success(), "{reply:?}");
                let version = command(out.join("screencomp"))
                    .arg("--version")
                    .output()
                    .unwrap();
                assert!(version.status.success(), "{reply:?}");
            });
        }

        #[test]
        fn a_persistent_transient_failure_is_bounded_names_the_url_and_leaves_no_file() {
            for_each_transient(|reply| {
                let run = download(vec![reply], Timing::Scaled);
                assert!(!run.success, "{reply:?}: {}", run.stderr);
                assert_eq!(run.hits.len(), MAX_ATTEMPTS, "{reply:?}");
                assert_no_files_left(&run);
                let backoff: u64 = SCALED_DELAYS_MS.iter().sum();
                let limit =
                    Duration::from_millis(backoff) + Duration::from_secs(MAX_ATTEMPTS as u64 + 30);
                assert!(run.elapsed < limit, "{reply:?}: {:?}", run.elapsed);
                let failure = run.stderr.lines().last().unwrap();
                assert!(
                    failure.contains(&format!("failed after {MAX_ATTEMPTS} attempts"))
                        && failure.contains(&run.url),
                    "{reply:?}: {failure}"
                );
                for (index, delay_ms) in SCALED_DELAYS_MS.iter().enumerate() {
                    let gap = run.hits[index + 1].at - run.hits[index].at;
                    assert!(
                        gap >= Duration::from_millis(*delay_ms),
                        "{reply:?}: attempt gap {index} was {gap:?}"
                    );
                }
            });
        }

        #[test]
        fn the_shipped_schedule_doubles_to_its_cap() {
            let run = download(vec![Reply::Status(503)], Timing::ShippedWithRecordedSleep);
            assert!(!run.success, "{}", run.stderr);
            assert_eq!(
                run.sleeps,
                [
                    "2.000", "4.000", "8.000", "16.000", "30.000", "30.000", "30.000"
                ]
            );
        }

        #[test]
        fn a_forbidden_download_stops_after_one_attempt_and_names_the_status() {
            let run = download(vec![Reply::Status(403)], Timing::Scaled);
            assert!(!run.success, "{}", run.stderr);
            assert_eq!(run.hits.len(), 1, "{}", run.stderr);
            assert_no_files_left(&run);
            let failure = run.stderr.lines().last().unwrap();
            assert!(
                failure.starts_with(&format!("download failed (HTTP 403): {}", run.url)),
                "{failure}"
            );
            assert!(!run.stderr.contains("retrying"), "{}", run.stderr);
        }

        #[test]
        fn a_missing_download_stops_after_one_attempt() {
            let run = download(vec![Reply::Status(404)], Timing::Scaled);
            assert!(!run.success, "{}", run.stderr);
            // install.sh reads exit 4 as "not uploaded yet".
            assert_eq!(run.code, Some(4), "{}", run.stderr);
            assert_eq!(run.hits.len(), 1);
            assert_no_files_left(&run);
            assert!(
                run.stderr
                    .lines()
                    .last()
                    .unwrap()
                    .starts_with(&format!("download not found (HTTP 404): {}", run.url)),
                "{}",
                run.stderr
            );
        }

        /// A `sleep` on the PATH that logs backoffs (fractional seconds, or all
        /// sleeps when `record_all`) without waiting, and really waits otherwise.
        fn sleep_stub(work: &Path, record_all: bool) -> (String, PathBuf) {
            let bin = work.join("sleep-bin");
            std::fs::create_dir(&bin).unwrap();
            let log = work.join("sleeps");
            let stub = bin.join("sleep");
            let whole = if record_all {
                ""
            } else {
                "exec /bin/sleep \"$1\""
            };
            std::fs::write(
                &stub,
                format!(
                    "#!/bin/sh\ncase \"$1\" in\n*.*) ;;\n*) {whole} ;;\nesac\necho \"$1\" >>'{}'\n",
                    path_str(&log)
                ),
            )
            .unwrap();
            make_executable(&stub);
            let path = std::env::var("PATH").unwrap();
            (format!("{}:{path}", path_str(&bin)), log)
        }

        fn make_executable(path: &Path) {
            let status = command("chmod").arg("+x").arg(path).status().unwrap();
            assert!(status.success());
        }

        fn read_lines(path: &Path) -> Vec<String> {
            std::fs::read_to_string(path)
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        /// Answers every request with `reply` until `healthy_after` backoffs are
        /// logged, then serves the archive: the failing phase spans whole
        /// cargo-binstall attempts however many requests each one makes.
        fn start_binstall_server(
            reply: Reply,
            sleeps: PathBuf,
            healthy_after: Option<usize>,
        ) -> String {
            archive();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/screencomp.tgz", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let sleeps = sleeps.clone();
                    std::thread::spawn(move || {
                        read_request(&mut stream);
                        if healthy_after.is_some_and(|after| read_lines(&sleeps).len() >= after) {
                            respond(&mut stream, 200, archive());
                            return;
                        }
                        match reply {
                            Reply::Status(status) => respond(&mut stream, status, b"failure"),
                            Reply::Hang => {
                                let mut sink = [0_u8; 64];
                                while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
                            }
                            _ => drop(stream),
                        }
                    });
                }
            });
            url
        }

        /// How one real cargo-binstall failure is provoked.
        #[derive(Clone, Copy, Debug)]
        struct BinstallCase {
            reply: Reply,
            attempt_timeout: &'static str,
            resolution_timeout: &'static str,
        }

        const fn binstall_reply(reply: Reply) -> BinstallCase {
            BinstallCase {
                reply,
                attempt_timeout: "60",
                resolution_timeout: "120",
            }
        }

        /// The script's own per-attempt limit stops a hung cargo-binstall.
        const WATCHDOG: BinstallCase = BinstallCase {
            reply: Reply::Hang,
            attempt_timeout: "2",
            resolution_timeout: "120",
        };

        const BINSTALL_TRANSIENT: [BinstallCase; 6] = [
            binstall_reply(Reply::Status(504)),
            binstall_reply(Reply::Status(503)),
            binstall_reply(Reply::Status(429)),
            binstall_reply(Reply::Drop),
            // cargo-binstall's own resolution timeout.
            BinstallCase {
                reply: Reply::Hang,
                attempt_timeout: "60",
                resolution_timeout: "1",
            },
            WATCHDOG,
        ];

        struct BinstallRun {
            work: TempDir,
            code: Option<i32>,
            stderr: String,
            stdout: String,
            sleeps: Vec<String>,
            elapsed: Duration,
        }

        /// Runs `scripts/binstall.sh` over the real cargo-binstall, as the recipes
        /// do, resolving a crate whose only package URL is the local server.
        fn binstall(case: BinstallCase, healthy_after: Option<usize>) -> BinstallRun {
            require_binstall();
            let work = TempDir::new().unwrap();
            let manifest = work.path().join("crate");
            std::fs::create_dir_all(manifest.join("src")).unwrap();
            std::fs::write(manifest.join("src/main.rs"), "fn main() {}\n").unwrap();
            std::fs::write(
                manifest.join("Cargo.toml"),
                "[package]\nname = \"screencomp\"\nversion = \"9.9.9\"\nedition = \"2021\"\n",
            )
            .unwrap();
            let (path, sleep_log) = sleep_stub(work.path(), false);
            let url = start_binstall_server(case.reply, sleep_log.clone(), healthy_after);
            let mut cmd = command("bash");
            cmd.arg("scripts/binstall.sh")
                .args(["--no-confirm", "--allow-insecure-http", "--no-track"])
                .args(["--strategies", "crate-meta-data"])
                .args(["--disable-strategies", "compile,quick-install"])
                .args(["--no-discover-github-token", "--disable-telemetry"])
                .args(["--maximum-resolution-timeout", case.resolution_timeout])
                .arg("--manifest-path")
                .arg(&manifest)
                .args(["--pkg-url", &url, "--pkg-fmt", "tgz"])
                .args(["--bin-dir", "{ bin }{ binary-ext }"])
                .arg("--root")
                .arg(work.path().join("root"))
                .arg("screencomp")
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env_remove("GITHUB_TOKEN")
                .env_remove("GH_TOKEN")
                .env("CARGO_HOME", work.path().join("cargo-home"))
                .env("PATH", path)
                .env("SCREENCOMP_BINSTALL_ATTEMPT_TIMEOUT", case.attempt_timeout);
            let stdout_path = work.path().join("stdout");
            let stderr_path = work.path().join("stderr");
            let (status, elapsed) = run_to_deadline(cmd, &stdout_path, &stderr_path);
            BinstallRun {
                code: status.code(),
                stderr: std::fs::read_to_string(&stderr_path).unwrap(),
                stdout: std::fs::read_to_string(&stdout_path).unwrap(),
                sleeps: read_lines(&sleep_log),
                elapsed,
                work,
            }
        }

        impl BinstallRun {
            fn output(&self) -> String {
                format!("stdout:\n{}\nstderr:\n{}", self.stdout, self.stderr)
            }

            fn binary(&self) -> PathBuf {
                self.work.path().join("root/bin/screencomp")
            }
        }

        fn for_each_binstall_case(cases: &[BinstallCase], check: impl Fn(BinstallCase) + Sync) {
            std::thread::scope(|scope| {
                for &case in cases {
                    let check = &check;
                    scope.spawn(move || check(case));
                }
            });
        }

        #[test]
        fn real_binstall_recovers_from_each_transient_failure() {
            for_each_binstall_case(&BINSTALL_TRANSIENT, |case| {
                let run = binstall(case, Some(2));
                assert_eq!(run.code, Some(0), "{case:?}: {}", run.output());
                assert_eq!(run.sleeps, ["5.000", "10.000"], "{case:?}");
                let version = command(run.binary()).arg("--version").output().unwrap();
                assert!(version.status.success(), "{case:?}");
            });
        }

        #[test]
        fn real_binstall_exhausts_bounded_attempts_on_a_persistent_transient_failure() {
            for_each_binstall_case(&BINSTALL_TRANSIENT, |case| {
                let run = binstall(case, None);
                assert_eq!(run.sleeps, ["5.000", "10.000", "20.000"], "{case:?}");
                assert!(!run.binary().exists(), "{case:?}");
                let failure = run.stderr.lines().last().unwrap();
                assert!(
                    failure.starts_with("cargo-binstall failed after 4 attempts"),
                    "{case:?}: {failure}"
                );
                assert!(run.elapsed < INSTALL_DEADLINE, "{case:?}");
            });
        }

        #[test]
        fn a_hung_binstall_is_stopped_at_each_attempts_limit() {
            let run = binstall(WATCHDOG, None);
            assert_eq!(run.code, Some(124), "{}", run.output());
            assert!(
                run.stderr.contains("last error: timed out after 2s"),
                "{}",
                run.output()
            );
            // Four 2s attempts, each stopped by TERM well inside the KILL grace.
            assert!(run.elapsed >= Duration::from_secs(8), "{:?}", run.elapsed);
            assert!(run.elapsed < Duration::from_secs(20), "{:?}", run.elapsed);
        }

        #[test]
        fn real_binstall_stops_after_one_attempt_on_a_permanent_failure() {
            for status in [404, 403] {
                let run = binstall(binstall_reply(Reply::Status(status)), None);
                assert_eq!(run.code, Some(94), "{status}: {}", run.output());
                assert!(run.sleeps.is_empty(), "{status}: {:?}", run.sleeps);
                assert!(
                    run.stderr
                        .lines()
                        .last()
                        .unwrap()
                        .starts_with("cargo-binstall failed with a permanent error (exit 94)"),
                    "{status}: {}",
                    run.output()
                );
            }
        }

        /// `scripts/download.sh` over a `curl` that always exits `code` and logs
        /// its arguments, for failures a plain-HTTP local server cannot provoke.
        fn download_with_curl_exiting(url: &str, code: u8) -> (bool, Vec<String>, String) {
            let work = TempDir::new().unwrap();
            let bin = work.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            let log = work.path().join("calls");
            let stub = bin.join("curl");
            std::fs::write(
                &stub,
                format!(
                    "#!/bin/sh\ncat >/dev/null\necho \"$*\" >>'{}'\nexit {code}\n",
                    path_str(&log)
                ),
            )
            .unwrap();
            make_executable(&stub);
            let output = command("bash")
                .arg("scripts/download.sh")
                .arg(url)
                .arg(work.path().join("dest"))
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env(
                    "PATH",
                    format!("{}:{}", path_str(&bin), std::env::var("PATH").unwrap()),
                )
                .env("SCREENCOMP_DOWNLOAD_RETRY_BASE_MS", "1")
                .env("SCREENCOMP_DOWNLOAD_RETRY_CAP_MS", "2")
                .output()
                .unwrap();
            (
                output.status.success(),
                read_lines(&log),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        }

        #[test]
        fn download_classifies_transport_failures_a_local_server_cannot_provoke() {
            // DNS, TLS handshake and HTTP/2 stream failures are retried.
            for code in [6, 35, 92] {
                let (success, calls, stderr) =
                    download_with_curl_exiting("https://example.invalid/asset", code);
                assert!(!success, "{code}");
                assert_eq!(calls.len(), MAX_ATTEMPTS, "{code}: {stderr}");
            }
            // A local write error and a certificate failure are permanent.
            for code in [23, 60] {
                let (success, calls, stderr) =
                    download_with_curl_exiting("https://example.invalid/asset", code);
                assert!(!success, "{code}");
                assert_eq!(calls.len(), 1, "{code}: {stderr}");
                assert!(stderr.contains(&format!("curl exit {code}")), "{stderr}");
            }
        }

        // Argument inspection because a real redirect needs a TLS server, and this
        // suite stays offline with no certificate to trust.
        #[test]
        fn an_https_download_refuses_a_downgrading_redirect() {
            let (_, https_calls, _) = download_with_curl_exiting("https://example.invalid/a", 23);
            assert!(
                https_calls[0].contains("--proto-redir =https"),
                "{https_calls:?}"
            );
            let (_, http_calls, _) = download_with_curl_exiting("http://example.invalid/a", 23);
            assert!(!http_calls[0].contains("--proto-redir"), "{http_calls:?}");
        }

        /// Runs `script` with `args` from the repository root with `env` set.
        fn script_failure(
            script: &str,
            args: &[&str],
            env: &[(&str, &str)],
        ) -> (Option<i32>, String) {
            let mut cmd = command("bash");
            cmd.arg(script)
                .args(args)
                .current_dir(env!("CARGO_MANIFEST_DIR"));
            for (key, value) in env {
                cmd.env(key, value);
            }
            let output = cmd.output().unwrap();
            (
                output.status.code(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        }

        #[test]
        fn download_refuses_bad_arguments_and_settings_before_any_request() {
            let url = "http://127.0.0.1:9/never-requested";
            for (args, env, expected, code) in [
                (vec![url], vec![], "usage: download.sh", 2),
                (
                    vec!["--output=/tmp/x", "dest"],
                    vec![],
                    "expected an http(s) URL",
                    2,
                ),
                (
                    vec![url, "dest"],
                    vec![("SCREENCOMP_DOWNLOAD_RETRY_BASE_MS", "0")],
                    "retry_base_ms must be a positive integer",
                    1,
                ),
                (
                    vec![url, "dest"],
                    vec![("SCREENCOMP_DOWNLOAD_BEARER_TOKEN", "bad\ntoken")],
                    "without control characters",
                    1,
                ),
            ] {
                let (status, stderr) = script_failure("scripts/download.sh", &args, &env);
                assert_eq!(status, Some(code), "{stderr}");
                assert!(stderr.contains(expected), "{expected}: {stderr}");
            }
        }

        /// `dir`'s `cargo-binstall` packed the way the host's release asset is.
        fn pack_binstall_dir(dir: &Path) -> Vec<u8> {
            let packed = dir.join("asset");
            let status = if cfg!(target_os = "macos") {
                command("zip")
                    .arg("-qj")
                    .arg(&packed)
                    .arg(dir.join("cargo-binstall"))
                    .status()
            } else {
                command("tar")
                    .arg("-czf")
                    .arg(&packed)
                    .arg("-C")
                    .arg(dir)
                    .arg("cargo-binstall")
                    .status()
            };
            assert!(status.unwrap().success());
            let file = if cfg!(target_os = "macos") {
                dir.join("asset.zip")
            } else {
                packed
            };
            std::fs::read(file).unwrap()
        }

        fn run_binstall_installer(body: Vec<u8>) -> (bool, String) {
            let (url, _hits) = start_asset_server(vec![Reply::Valid], body);
            let work = TempDir::new().unwrap();
            let output = command("bash")
                .arg("scripts/install-cargo-binstall.sh")
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("CARGO_HOME", work.path().join("cargo-home"))
                .env("SCREENCOMP_BINSTALL_RELEASE_URL", &url)
                .output()
                .unwrap();
            (
                output.status.success(),
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        }

        #[test]
        fn the_binstall_installer_names_a_corrupt_asset() {
            let (success, stderr) = run_binstall_installer(b"not an archive".to_vec());
            assert!(!success, "{stderr}");
            assert!(stderr.contains("could not extract"), "{stderr}");
            assert!(stderr.contains("ACTION:"), "{stderr}");
        }

        #[test]
        fn the_binstall_installer_names_a_failed_self_install() {
            let dir = TempDir::new().unwrap();
            let binary = dir.path().join("cargo-binstall");
            std::fs::write(&binary, "#!/bin/sh\nexit 7\n").unwrap();
            make_executable(&binary);
            let (success, stderr) = run_binstall_installer(pack_binstall_dir(dir.path()));
            assert!(!success, "{stderr}");
            assert!(stderr.contains("could not install itself"), "{stderr}");
            assert!(stderr.contains("ACTION:"), "{stderr}");
        }

        #[test]
        fn the_rustup_install_keeps_rustup_inits_exit_code_and_names_the_next_step() {
            let work = TempDir::new().unwrap();
            let (url, _hits) =
                start_asset_server(vec![Reply::Valid], b"#!/bin/sh\nexit 3\n".to_vec());
            let mut cmd = command("bash");
            cmd.args(["scripts/install-rustup.sh", "-y"])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("RUSTUP_UPDATE_ROOT", &url);
            let stdout_path = work.path().join("stdout");
            let stderr_path = work.path().join("stderr");
            let (status, _) = run_to_deadline(cmd, &stdout_path, &stderr_path);
            let stderr = std::fs::read_to_string(&stderr_path).unwrap();
            assert_eq!(status.code(), Some(3), "{stderr}");
            assert!(stderr.contains("rustup-init failed"), "{stderr}");
            assert!(stderr.contains("ACTION:"), "{stderr}");
        }

        #[test]
        fn a_download_that_cannot_be_renamed_into_place_says_so() {
            archive();
            let server = start_server(plan_for(Op::Archive, vec![Reply::Valid]));
            let work = TempDir::new().unwrap();
            let bin = work.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            let stub = bin.join("mv");
            std::fs::write(&stub, "#!/bin/sh\nexit 1\n").unwrap();
            make_executable(&stub);
            let dest = work.path().join("tool.tar.gz");
            let output = command("bash")
                .arg("scripts/download.sh")
                .arg(format!("{}{TOOL_PATH}", server.url))
                .arg(&dest)
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env(
                    "PATH",
                    format!("{}:{}", path_str(&bin), std::env::var("PATH").unwrap()),
                )
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{stderr}");
            assert!(stderr.contains("could not be written"), "{stderr}");
            assert!(stderr.contains("ACTION:"), "{stderr}");
            assert!(!dest.exists());
            let leftovers: Vec<_> = std::fs::read_dir(work.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.contains(".part."))
                .collect();
            assert!(leftovers.is_empty(), "{leftovers:?}");
        }

        #[test]
        fn a_release_whose_assets_cannot_be_named_skips_the_install() {
            let work = TempDir::new().unwrap();
            let bin = work.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            let stub = bin.join("uname");
            std::fs::write(&stub, "#!/bin/sh\necho Plan9\n").unwrap();
            make_executable(&stub);
            let github_path = work.path().join("github-path");
            let output = command("bash")
                .arg("scripts/sync-demo-install.sh")
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("HAVE_TOKEN", "present")
                .env("EVENT_NAME", "release")
                .env("RELEASE_TAG", TAG)
                .env("GITHUB_PATH", &github_path)
                .env(
                    "PATH",
                    format!("{}:{}", path_str(&bin), std::env::var("PATH").unwrap()),
                )
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{stdout}");
            assert!(stdout.contains("could not name the assets"), "{stdout}");
            assert!(!github_path.exists());
        }

        #[test]
        fn listing_assets_refuses_a_tag_that_cannot_name_a_file() {
            for tag in ["v1/../../x", "v1\nv2"] {
                let (status, stderr) = script_failure(
                    "scripts/install.sh",
                    &["--list-assets", "--version", tag],
                    &[],
                );
                assert_eq!(status, Some(1), "{tag}: {stderr}");
                assert!(stderr.contains("invalid release tag"), "{tag}: {stderr}");
            }
        }

        /// The lines of a downloader that state its retry policy.
        fn retry_policy(script: &str) -> Vec<String> {
            let mut lines: Vec<String> = script
                .lines()
                .map(str::trim)
                .filter(|line| {
                    line.starts_with("max_attempts=")
                        || line.starts_with("408 | 429 | 5??)")
                        || line.starts_with("5 | 6 | 7 |")
                        || line.contains("--proto-redir")
                        || line.contains("--connect-timeout")
                        || line.contains("--tlsv1.2")
                        || line.ends_with(":-60}\"")
                        || line.ends_with(":-2000}\"")
                        || line.ends_with(":-30000}\"")
                })
                .map(|line| {
                    let line = line.replace("SCREENCOMP_INSTALL_", "SCREENCOMP_DOWNLOAD_");
                    // Only the policy's flags: the two call sites order paths differently.
                    if line.contains("curl -fsSL") {
                        "curl --tlsv1.2 redirect-args".to_owned()
                    } else {
                        line.replace("--config - ", "")
                    }
                })
                .collect();
            lines.sort();
            lines
        }

        #[test]
        fn the_action_and_the_repository_downloader_share_one_retry_policy() {
            let action = action_step_script(&repo_file("action.yml"), "Install screencomp");
            let downloader = repo_file("scripts/download.sh");
            let policy = retry_policy(&downloader);
            assert_eq!(policy.len(), 9, "{policy:?}");
            assert_eq!(retry_policy(&action), policy);
        }

        #[test]
        fn listing_assets_needs_a_version() {
            let (status, stderr) = script_failure("scripts/install.sh", &["--list-assets"], &[]);
            assert_eq!(status, Some(1), "{stderr}");
            assert!(stderr.contains("--list-assets needs --version"), "{stderr}");
        }

        /// A scratch PATH holding `just` and a `curl` that delivers `fixture`
        /// (or a 404 when absent), so a recipe's own composition really runs.
        struct Provisioning {
            work: TempDir,
            bin: PathBuf,
            urls: PathBuf,
        }

        impl Provisioning {
            fn new(fixture: Option<&[u8]>) -> Self {
                let work = TempDir::new().unwrap();
                let bin = work.path().join("path-bin");
                std::fs::create_dir(&bin).unwrap();
                std::os::unix::fs::symlink(command_path("just"), bin.join("just")).unwrap();
                let urls = work.path().join("urls");
                let delivery = match fixture {
                    Some(bytes) => {
                        let file = work.path().join("fixture");
                        std::fs::write(&file, bytes).unwrap();
                        format!("cp '{}' \"$out\"\nprintf 200\n", path_str(&file))
                    }
                    None => "printf 404\nexit 22\n".to_owned(),
                };
                let stub = bin.join("curl");
                std::fs::write(
                    &stub,
                    format!(
                        "#!/bin/bash\ncat >/dev/null\nprev=\nfor arg; do [ \"$prev\" = -o ] && out=$arg; prev=$arg; done\necho \"$prev\" >>'{}'\n{delivery}",
                        path_str(&urls)
                    ),
                )
                .unwrap();
                make_executable(&stub);
                Self { work, bin, urls }
            }

            fn path(&self) -> String {
                format!("{}:/usr/bin:/bin", path_str(&self.bin))
            }

            fn run_recipe(&self, recipe: &str) -> (bool, String) {
                let output = command("just")
                    .arg(recipe)
                    .current_dir(env!("CARGO_MANIFEST_DIR"))
                    .env("PATH", self.path())
                    .env("CARGO_HOME", self.work.path().join("cargo-home"))
                    .env("HOME", self.work.path())
                    .output()
                    .unwrap();
                (
                    output.status.success(),
                    String::from_utf8_lossy(&output.stderr).into_owned(),
                )
            }

            fn installed(&self, tool: &str) -> PathBuf {
                self.work.path().join("cargo-home/bin").join(tool)
            }
        }

        /// A tar.gz holding one executable named `tool`.
        fn tool_archive(tool: &str) -> Vec<u8> {
            let dir = TempDir::new().unwrap();
            let binary = dir.path().join(tool);
            std::fs::write(&binary, "#!/bin/sh\necho provisioned\n").unwrap();
            make_executable(&binary);
            let packed = dir.path().join("packed.tgz");
            let status = command("tar")
                .arg("-czf")
                .arg(&packed)
                .arg("-C")
                .arg(dir.path())
                .arg(tool)
                .status()
                .unwrap();
            assert!(status.success());
            std::fs::read(packed).unwrap()
        }

        fn assert_provisioned(tool: &str, setup: &Provisioning, stderr: &str) {
            let output = command(setup.installed(tool)).output().unwrap();
            assert!(output.status.success(), "{tool}: {stderr}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).trim(),
                "provisioned",
                "{tool}"
            );
        }

        #[test]
        fn the_actionlint_recipe_extracts_what_it_downloaded() {
            let setup = Provisioning::new(Some(&tool_archive("actionlint")));
            let (success, stderr) = setup.run_recipe("_ensure-actionlint");
            assert!(success, "{stderr}");
            assert_provisioned("actionlint", &setup, &stderr);
            let urls = read_lines(&setup.urls);
            assert_eq!(urls.len(), 1, "{urls:?}");
            assert!(
                urls[0].contains("/rhysd/actionlint/releases/download/v"),
                "{urls:?}"
            );
        }

        #[test]
        fn the_actionlint_recipe_names_a_corrupt_archive() {
            let setup = Provisioning::new(Some(b"not an archive"));
            let (success, stderr) = setup.run_recipe("_ensure-actionlint");
            assert!(!success, "{stderr}");
            assert!(stderr.contains("could not extract actionlint"), "{stderr}");
            assert!(!setup.installed("actionlint").exists());
        }

        #[test]
        fn the_single_binary_recipes_install_an_executable() {
            for (recipe, tool, repository) in [
                ("_ensure-lefthook", "lefthook", "/evilmartians/lefthook/"),
                ("_ensure-hadolint", "hadolint", "/hadolint/hadolint/"),
            ] {
                let setup = Provisioning::new(Some(b"#!/bin/sh\necho provisioned\n"));
                let (success, stderr) = setup.run_recipe(recipe);
                assert!(success, "{recipe}: {stderr}");
                assert_provisioned(tool, &setup, &stderr);
                let urls = read_lines(&setup.urls);
                assert!(urls[0].contains(repository), "{recipe}: {urls:?}");
            }
        }

        #[test]
        fn every_tool_recipe_stops_at_once_on_a_404() {
            for (recipe, tool) in [
                ("_ensure-actionlint", "actionlint"),
                ("_ensure-lefthook", "lefthook"),
                ("_ensure-hadolint", "hadolint"),
            ] {
                let setup = Provisioning::new(None);
                let (success, stderr) = setup.run_recipe(recipe);
                assert!(!success, "{recipe}: {stderr}");
                assert_eq!(read_lines(&setup.urls).len(), 1, "{recipe}: {stderr}");
                assert!(
                    stderr.contains("download not found (HTTP 404)"),
                    "{recipe}: {stderr}"
                );
                assert!(!setup.installed(tool).exists(), "{recipe}");
            }
        }

        /// `Provisioning`'s PATH plus a supported `cargo-binstall` logging each
        /// install's arguments and exiting `code`, and stubs for `extra` tools.
        fn with_binstall_stub(setup: &Provisioning, code: u8, extra: &[&str]) -> PathBuf {
            let log = setup.work.path().join("binstall-args");
            let stub = setup.bin.join("cargo-binstall");
            std::fs::write(
                &stub,
                format!(
                    "#!/bin/sh\n[ \"$1\" = -V ] && echo '{}' && exit\necho \"$*\" >>'{}'\nexit {code}\n",
                    min_binstall_version(),
                    path_str(&log)
                ),
            )
            .unwrap();
            make_executable(&stub);
            for tool in extra {
                let path = setup.bin.join(tool);
                std::fs::write(&path, "#!/bin/sh\n").unwrap();
                make_executable(&path);
            }
            log
        }

        #[test]
        fn ensure_tools_installs_only_the_missing_tool_without_a_source_fallback() {
            let setup = Provisioning::new(None);
            let log = with_binstall_stub(
                &setup,
                0,
                &["cargo-nextest", "cargo-llvm-cov", "cargo-deny"],
            );
            let (success, stderr) = setup.run_recipe("_ensure-tools");
            assert!(success, "{stderr}");
            assert_eq!(
                read_lines(&log),
                ["--no-confirm --disable-strategies compile cargo-machete"],
                "{stderr}"
            );
        }

        #[test]
        fn ensure_tools_fails_once_on_a_permanent_binstall_failure() {
            let setup = Provisioning::new(None);
            let log = with_binstall_stub(
                &setup,
                94,
                &["cargo-nextest", "cargo-llvm-cov", "cargo-deny"],
            );
            let (success, stderr) = setup.run_recipe("_ensure-tools");
            assert!(!success, "{stderr}");
            assert_eq!(read_lines(&log).len(), 1, "{stderr}");
            assert!(stderr.contains("permanent error (exit 94)"), "{stderr}");
        }

        #[test]
        fn bench_tools_installs_the_pinned_tools_through_the_retrying_wrapper() {
            let setup = Provisioning::new(None);
            let log = with_binstall_stub(&setup, 0, &[]);
            let (success, stderr) = setup.run_recipe("bench-tools");
            assert!(success, "{stderr}");
            let calls = read_lines(&log);
            assert_eq!(calls.len(), 1, "{stderr}");
            for tool in ["hyperfine@", "critcmp@", "samply@"] {
                assert!(calls[0].contains(tool), "{tool}: {calls:?}");
            }
            assert!(calls[0].starts_with("--no-confirm "), "{calls:?}");
        }

        /// Runs `setup.sh`'s real `ensure_rust` on a machine without rustup; the
        /// served rustup-init records its arguments and puts a `rustup` on PATH.
        fn ensure_rust(replies: Vec<Reply>, setup: &Provisioning) -> (bool, Vec<Instant>, String) {
            let log = setup.work.path().join("rustup-init-args");
            let rustup = setup.bin.join("rustup");
            let body = format!(
                "#!/bin/sh\necho \"$*\" >'{}'\nprintf '#!/bin/sh\\n' >'{rustup}'\nchmod +x '{rustup}'\n",
                path_str(&log),
                rustup = path_str(&rustup)
            );
            let (url, hits) = start_asset_server(replies, body.into_bytes());
            // setup.sh finds its siblings from its own path, so it runs from a copy
            // of them with only the trailing `main "$@"` removed.
            let root = setup.work.path().join("clone");
            let scripts = root.join("scripts");
            std::fs::create_dir_all(&scripts).unwrap();
            for sibling in ["setup-lib.sh", "download.sh", "install-rustup.sh"] {
                let shipped = repo_file(&format!("scripts/{sibling}"));
                std::fs::write(scripts.join(sibling), shipped).unwrap();
            }
            let shipped = repo_file("scripts/setup.sh");
            let without_main = shipped.strip_suffix("main \"$@\"\n").unwrap();
            let copy = scripts.join("setup.sh");
            std::fs::write(&copy, without_main).unwrap();
            let script = format!("source '{}'; ensure_rust", path_str(&copy));
            let output = command("bash")
                .args(["-c", &script])
                .current_dir(&root)
                .env("PATH", setup.path())
                .env("HOME", setup.work.path())
                .env("RUSTUP_UPDATE_ROOT", &url)
                .env("SCREENCOMP_DOWNLOAD_RETRY_BASE_MS", "1")
                .env("SCREENCOMP_DOWNLOAD_RETRY_CAP_MS", "2")
                .output()
                .unwrap();
            let recorded = hits.lock().unwrap().clone();
            (
                output.status.success(),
                recorded,
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        }

        #[test]
        fn setup_installs_rustup_through_the_retrying_download() {
            let setup = Provisioning::new(None);
            std::fs::remove_file(setup.bin.join("curl")).unwrap();
            let (success, hits, stderr) =
                ensure_rust(vec![Reply::Status(503), Reply::Valid], &setup);
            assert!(success, "{stderr}");
            assert_eq!(hits.len(), 2, "{stderr}");
            assert_eq!(
                read_lines(&setup.work.path().join("rustup-init-args")),
                ["-y --profile minimal --no-modify-path"]
            );
        }

        #[test]
        fn setup_stops_at_once_when_rustup_init_is_missing() {
            let setup = Provisioning::new(None);
            std::fs::remove_file(setup.bin.join("curl")).unwrap();
            let (success, hits, stderr) = ensure_rust(vec![Reply::Status(404)], &setup);
            assert!(!success, "{stderr}");
            assert_eq!(hits.len(), 1, "{stderr}");
            assert!(stderr.contains("download not found (HTTP 404)"), "{stderr}");
        }

        /// The `Install release-plz` step's shell, installing into `bin`.
        fn release_plz_step(bin: &Path) -> String {
            let workflow = repo_file(".github/workflows/release-plz.yml");
            let start = workflow.find("- name: Install release-plz").unwrap();
            let body = workflow[start..].split_once("run: |\n").unwrap().1;
            let lines: Vec<&str> = body
                .lines()
                .take_while(|line| line.starts_with("          "))
                .map(|line| &line[10..])
                .collect();
            lines.join("\n").replace("/usr/local/bin", &path_str(bin))
        }

        fn run_release_plz_step(setup: &Provisioning) -> (bool, String) {
            let output = command("bash")
                .args(["-eo", "pipefail", "-c", &release_plz_step(&setup.bin)])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("PATH", setup.path())
                .env("RELEASE_PLZ_VERSION", "1.2.3")
                .output()
                .unwrap();
            (
                output.status.success(),
                format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                ),
            )
        }

        #[test]
        fn the_release_plz_step_runs_the_binary_it_downloaded() {
            let setup = Provisioning::new(Some(&tool_archive("release-plz")));
            let (success, output) = run_release_plz_step(&setup);
            assert!(success, "{output}");
            assert!(output.contains("provisioned"), "{output}");
            let urls = read_lines(&setup.urls);
            assert!(urls[0].contains("release-plz-v1.2.3/"), "{urls:?}");
        }

        #[test]
        fn the_release_plz_step_stops_at_once_on_a_404() {
            let setup = Provisioning::new(None);
            let (success, output) = run_release_plz_step(&setup);
            assert!(!success, "{output}");
            assert_eq!(read_lines(&setup.urls).len(), 1, "{output}");
            assert!(!setup.bin.join("release-plz").exists());
        }

        /// `scripts/download.sh` onto an existing file, with `env` applied.
        fn download_over_existing(
            reply: Reply,
            env: &[(&str, &str)],
        ) -> (bool, Vec<u8>, Vec<Hit>, String) {
            archive();
            let server = start_server(plan_for(Op::Archive, vec![reply]));
            let work = TempDir::new().unwrap();
            let dest = work.path().join("tool.tar.gz");
            std::fs::write(&dest, b"previous contents").unwrap();
            let mut cmd = command("bash");
            cmd.arg("scripts/download.sh")
                .arg(format!("{}{TOOL_PATH}", server.url))
                .arg(&dest)
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("SCREENCOMP_DOWNLOAD_ATTEMPT_TIMEOUT", "2")
                .env("SCREENCOMP_DOWNLOAD_RETRY_BASE_MS", "1")
                .env("SCREENCOMP_DOWNLOAD_RETRY_CAP_MS", "2");
            for (key, value) in env {
                cmd.env(key, value);
            }
            let output = cmd.output().unwrap();
            let hits = server.hits.lock().unwrap().clone();
            (
                output.status.success(),
                std::fs::read(&dest).unwrap(),
                hits,
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        }

        #[test]
        fn a_failed_download_keeps_the_existing_file_and_a_good_one_replaces_it() {
            for reply in [Reply::Status(404), Reply::Status(503), Reply::Truncated] {
                let (success, contents, _, stderr) = download_over_existing(reply, &[]);
                assert!(!success, "{reply:?}: {stderr}");
                assert_eq!(contents, b"previous contents", "{reply:?}");
            }
            let (success, contents, _, stderr) = download_over_existing(Reply::Valid, &[]);
            assert!(success, "{stderr}");
            assert_eq!(contents, archive());
        }

        #[test]
        fn a_token_with_config_metacharacters_reaches_the_server_intact() {
            let token = r#"a"b\c"#;
            let (success, _, hits, stderr) = download_over_existing(
                Reply::Valid,
                &[("SCREENCOMP_DOWNLOAD_BEARER_TOKEN", token)],
            );
            assert!(success, "{stderr}");
            assert_eq!(hits[0].authorization, Some(format!("Bearer {token}")));
        }

        #[test]
        fn a_directory_destination_is_refused_before_any_request() {
            let work = TempDir::new().unwrap();
            let (status, stderr) = script_failure(
                "scripts/download.sh",
                &["http://127.0.0.1:9/never", &path_str(work.path())],
                &[],
            );
            assert_eq!(status, Some(2), "{stderr}");
            assert!(stderr.contains("is a directory"), "{stderr}");
        }

        #[test]
        fn install_sh_refuses_a_base_url_that_is_not_http() {
            let (status, stderr) = script_failure(
                "scripts/install.sh",
                &["--version", TAG],
                &[("SCREENCOMP_INSTALL_GITHUB_URL", "file:///etc/passwd")],
            );
            assert_eq!(status, Some(1), "{stderr}");
            assert!(stderr.contains("expected an http(s) base URL"), "{stderr}");
        }

        #[test]
        fn binstall_refuses_bad_timing_settings_before_running_anything() {
            let (status, stderr) = script_failure(
                "scripts/binstall.sh",
                &["never-installed"],
                &[("SCREENCOMP_BINSTALL_ATTEMPT_TIMEOUT", "soon")],
            );
            assert_eq!(status, Some(1), "{stderr}");
            assert!(stderr.contains("attempt_timeout must be"), "{stderr}");
        }

        #[test]
        fn the_sync_demo_install_is_a_no_op_without_its_token() {
            let work = TempDir::new().unwrap();
            let github_path = work.path().join("github-path");
            let output = command("bash")
                .arg("scripts/sync-demo-install.sh")
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("HAVE_TOKEN", "")
                .env("GITHUB_PATH", &github_path)
                .env("HOME", work.path())
                .output()
                .unwrap();
            assert!(output.status.success());
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("skipping screencomp install")
            );
            assert!(!github_path.exists());
        }

        /// The URL each bootstrap installer requests for a stubbed `uname`.
        fn requested_url(script: &str, os: &str, machine: &str) -> (bool, String) {
            requested_url_with_ldd(script, os, machine, "ldd (GNU libc) 2.39")
        }

        fn requested_url_with_ldd(
            script: &str,
            os: &str,
            machine: &str,
            ldd: &str,
        ) -> (bool, String) {
            let work = TempDir::new().unwrap();
            let bin = work.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            let stub = bin.join("uname");
            std::fs::write(
                &stub,
                format!(
                    "#!/bin/sh\ncase \"$1\" in\n-s) echo {os} ;;\n*) echo {machine} ;;\nesac\n"
                ),
            )
            .unwrap();
            make_executable(&stub);
            let ldd_stub = bin.join("ldd");
            // musl's ldd prints to stderr and exits 1 for --version.
            let body = if ldd.contains("musl") {
                format!("#!/bin/sh\necho '{ldd}' >&2\nexit 1\n")
            } else {
                format!("#!/bin/sh\necho '{ldd}'\n")
            };
            std::fs::write(&ldd_stub, body).unwrap();
            make_executable(&ldd_stub);
            let (url, _hits) = start_asset_server(vec![Reply::Status(404)], Vec::new());
            let path = format!("{}:{}", path_str(&bin), std::env::var("PATH").unwrap());
            let output = command("bash")
                .arg(script)
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("PATH", path)
                .env("SCREENCOMP_BINSTALL_RELEASE_URL", &url)
                .env("RUSTUP_UPDATE_ROOT", &url)
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            (output.status.success(), stderr.replace(&url, "SERVER"))
        }

        #[test]
        fn the_bootstrap_installers_request_each_platforms_published_asset() {
            for (script, os, machine, expected) in [
                (
                    "scripts/install-cargo-binstall.sh",
                    "Linux",
                    "x86_64",
                    "SERVER/cargo-binstall-x86_64-unknown-linux-musl.tgz",
                ),
                (
                    "scripts/install-cargo-binstall.sh",
                    "Linux",
                    "aarch64",
                    "SERVER/cargo-binstall-aarch64-unknown-linux-musl.tgz",
                ),
                (
                    "scripts/install-cargo-binstall.sh",
                    "Linux",
                    "armv7l",
                    "SERVER/cargo-binstall-armv7-unknown-linux-musleabihf.tgz",
                ),
                (
                    "scripts/install-cargo-binstall.sh",
                    "Darwin",
                    "arm64",
                    "SERVER/cargo-binstall-universal-apple-darwin.zip",
                ),
                (
                    "scripts/install-cargo-binstall.sh",
                    "MINGW64_NT-10.0",
                    "x86_64",
                    "SERVER/cargo-binstall-x86_64-pc-windows-msvc.zip",
                ),
                (
                    "scripts/install-rustup.sh",
                    "Darwin",
                    "arm64",
                    "SERVER/dist/aarch64-apple-darwin/rustup-init",
                ),
                (
                    "scripts/install-rustup.sh",
                    "Darwin",
                    "x86_64",
                    "SERVER/dist/x86_64-apple-darwin/rustup-init",
                ),
            ] {
                let (success, stderr) = requested_url(script, os, machine);
                assert!(!success, "{script} {os} {machine}");
                assert!(
                    stderr.contains(&format!("HTTP 404): {expected}.")),
                    "{script} {os} {machine}: {stderr}"
                );
            }
        }

        #[test]
        fn the_bootstrap_installers_select_riscv_musl_and_refuse_an_unknown_architecture() {
            let (_, riscv) = requested_url("scripts/install-cargo-binstall.sh", "Linux", "riscv64");
            assert!(
                riscv
                    .contains("HTTP 404): SERVER/cargo-binstall-riscv64gc-unknown-linux-musl.tgz."),
                "{riscv}"
            );
            for (ldd, libc) in [
                ("musl libc (x86_64)", "musl"),
                ("ldd (GNU libc) 2.39", "gnu"),
            ] {
                let (_, rustup) =
                    requested_url_with_ldd("scripts/install-rustup.sh", "Linux", "x86_64", ldd);
                let expected =
                    format!("HTTP 404): SERVER/dist/x86_64-unknown-linux-{libc}/rustup-init.");
                assert!(rustup.contains(&expected), "{ldd}: {rustup}");
            }
            let (success, stderr) = requested_url("scripts/install-rustup.sh", "Linux", "ppc64le");
            assert!(!success);
            assert!(
                stderr.contains("unsupported architecture ppc64le"),
                "{stderr}"
            );
            assert!(stderr.contains("ACTION:"), "{stderr}");
        }

        #[test]
        fn the_bootstrap_installers_name_an_unsupported_platform() {
            for script in [
                "scripts/install-cargo-binstall.sh",
                "scripts/install-rustup.sh",
            ] {
                let (success, stderr) = requested_url(script, "Plan9", "x86_64");
                assert!(!success, "{script}");
                assert!(
                    stderr.contains("unsupported OS Plan9"),
                    "{script}: {stderr}"
                );
                assert!(stderr.contains("ACTION:"), "{script}: {stderr}");
            }
        }

        struct SyncInstall {
            _work: TempDir,
            hits: Vec<Hit>,
            success: bool,
            output: String,
            binary: PathBuf,
            github_path: PathBuf,
            sleeps: Vec<String>,
            gh_calls: usize,
            url: String,
        }

        impl SyncInstall {
            fn attempts(&self, op: Op) -> Vec<Instant> {
                self.hits
                    .iter()
                    .filter(|hit| hit.op == op)
                    .map(|hit| hit.at)
                    .collect()
            }

            fn assert_installed(&self, context: &str) {
                let version = command(&self.binary).arg("--version").output().unwrap();
                assert!(version.status.success(), "{context}: {}", self.output);
                assert!(self.github_path.exists(), "{context}: {}", self.output);
            }

            fn assert_skipped_install(&self, context: &str) {
                // The step stays green so the demo refresh still runs.
                assert!(self.success, "{context}: {}", self.output);
                assert!(!self.binary.exists(), "{context}: {}", self.output);
                assert!(!self.github_path.exists(), "{context}: {}", self.output);
                assert!(self.output.contains("::warning::"), "{context}");
            }
        }

        /// A `gh` that lists the release's assets as `starter` until poll `ready_at`
        /// (1-based), then `uploaded`, applying the caller's real `--jq` filter. It
        /// fails like an unreachable API on the first poll.
        fn gh_stub(work: &Path, ready_at: usize) -> (PathBuf, PathBuf) {
            let bin = work.join("gh-bin");
            std::fs::create_dir(&bin).unwrap();
            let log = work.join("gh-calls");
            let stub = bin.join("gh");
            std::fs::write(
                &stub,
                format!(
                    "#!/bin/sh\necho \"$*\" >>'{log}'\ncalls=$(wc -l <'{log}')\n\
                     [ \"$calls\" -gt 1 ] || exit 1\n\
                     state=starter\n[ \"$calls\" -lt {ready_at} ] || state=uploaded\n\
                     prev=\nfor arg; do [ \"$prev\" = --jq ] && query=$arg; prev=$arg; done\n\
                     body=\nfor name in $(scripts/install.sh --list-assets --version {TAG}); do\n\
                     body=\"$body${{body:+,}}{{\\\"name\\\":\\\"$name\\\",\\\"state\\\":\\\"$state\\\"}}\"\ndone\n\
                     printf '{{\"assets\":[%s]}}\\n' \"$body\" | jq -r \"$query\"\n",
                    log = path_str(&log)
                ),
            )
            .unwrap();
            make_executable(&stub);
            (bin, log)
        }

        /// Runs sync-demo.yml's install step script against the local server.
        fn sync_install(plan: Plan, release_ready_at: Option<usize>) -> SyncInstall {
            archive();
            let server = start_server(plan);
            let work = TempDir::new().unwrap();
            let home = work.path().join("home");
            std::fs::create_dir(&home).unwrap();
            let github_path = work.path().join("github-path");
            let mut cmd = command("bash");
            cmd.arg("scripts/sync-demo-install.sh")
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("HAVE_TOKEN", "present")
                .env("GITHUB_TOKEN", "test-token")
                .env("GITHUB_REPOSITORY", "owner/repo")
                .env("GITHUB_PATH", &github_path)
                .env("HOME", &home)
                .env("SCREENCOMP_INSTALL_GITHUB_URL", &server.url)
                .env(
                    "SCREENCOMP_INSTALL_GITHUB_API_URL",
                    format!("{}/api", server.url),
                )
                .env("SCREENCOMP_DOWNLOAD_ATTEMPT_TIMEOUT", "2")
                .env("SCREENCOMP_DOWNLOAD_RETRY_BASE_MS", "20")
                .env("SCREENCOMP_DOWNLOAD_RETRY_CAP_MS", "80")
                .env("SCREENCOMP_INSTALL_RETRY_BASE_MS", "20")
                .env("SCREENCOMP_INSTALL_RETRY_CAP_MS", "80");
            shorten_publish_wait(&mut cmd);
            let mut sleep_log = None;
            let mut gh_log = None;
            match release_ready_at {
                Some(ready_at) => {
                    let (path, sleeps) = sleep_stub(work.path(), true);
                    let (gh, calls) = gh_stub(work.path(), ready_at);
                    cmd.env("EVENT_NAME", "release")
                        .env("RELEASE_TAG", TAG)
                        .env("PATH", format!("{}:{path}", path_str(&gh)));
                    sleep_log = Some(sleeps);
                    gh_log = Some(calls);
                }
                None => {
                    cmd.env("EVENT_NAME", "push").env("RELEASE_TAG", "");
                }
            }
            let stdout_path = work.path().join("stdout");
            let stderr_path = work.path().join("stderr");
            let (status, _) = run_to_deadline(cmd, &stdout_path, &stderr_path);
            SyncInstall {
                hits: server.hits.lock().unwrap().clone(),
                success: status.success(),
                output: format!(
                    "{}{}",
                    std::fs::read_to_string(&stdout_path).unwrap(),
                    std::fs::read_to_string(&stderr_path).unwrap()
                ),
                binary: home.join(".local/bin/screencomp"),
                github_path,
                sleeps: sleep_log.map_or_else(Vec::new, |log| read_lines(&log)),
                gh_calls: gh_log.map_or(0, |log| read_lines(&log).len()),
                url: server.url,
                _work: work,
            }
        }

        #[test]
        fn the_sync_demo_install_recovers_from_transient_failures_on_every_request() {
            for_each_case(&TRANSIENT, |op, reply| {
                let run = sync_install(plan_for(op, vec![reply, reply, Reply::Valid]), None);
                run.assert_installed(&format!("{op:?}/{reply:?}"));
                assert_eq!(
                    run.attempts(op).len(),
                    3,
                    "{op:?}/{reply:?}: {}",
                    run.output
                );
            });
        }

        #[test]
        fn the_sync_demo_install_gives_up_after_bounded_growing_attempts() {
            for_each_case(&TRANSIENT, |op, reply| {
                let context = format!("{op:?}/{reply:?}");
                let run = sync_install(plan_for(op, vec![reply]), None);
                run.assert_skipped_install(&context);
                let attempts = run.attempts(op);
                assert_eq!(attempts.len(), MAX_ATTEMPTS, "{context}: {}", run.output);
                assert!(
                    run.output
                        .contains(&format!("failed after {MAX_ATTEMPTS} attempts"))
                        && run.output.contains(&run.url),
                    "{context}: {}",
                    run.output
                );
                for (index, delay_ms) in SCALED_DELAYS_MS.iter().enumerate() {
                    let gap = attempts[index + 1] - attempts[index];
                    assert!(
                        gap >= Duration::from_millis(*delay_ms),
                        "{context}: attempt gap {index} was {gap:?}"
                    );
                }
            });
        }

        #[test]
        fn the_sync_demo_install_stops_at_once_on_a_missing_release() {
            let run = sync_install(plan_for(Op::Lookup, vec![Reply::Status(404)]), None);
            run.assert_skipped_install("lookup");
            assert_eq!(run.attempts(Op::Lookup).len(), 1, "{}", run.output);
            assert!(
                run.output.contains("download not found (HTTP 404)"),
                "{}",
                run.output
            );
        }

        #[test]
        fn the_sync_demo_install_waits_out_a_missing_asset_to_the_deadline() {
            for op in [Op::Archive, Op::Checksum] {
                let run = sync_install(plan_for(op, vec![Reply::Status(404)]), None);
                run.assert_skipped_install(&format!("{op:?}"));
                assert!(run.attempts(op).len() > 1, "{op:?}: {}", run.output);
                assert!(
                    run.output.contains(&format!(
                        "of release {TAG} is still not found (HTTP 404) {PUBLISH_WAIT_S}s after the install started"
                    )),
                    "{op:?}: {}",
                    run.output
                );
            }
        }

        #[test]
        fn the_sync_demo_install_sends_its_token_only_to_the_api() {
            let run = sync_install(Plan::new(), None);
            run.assert_installed("happy path");
            for hit in &run.hits {
                let expected = (hit.op == Op::Lookup).then(|| "Bearer test-token".to_owned());
                assert_eq!(hit.authorization, expected, "{:?}", hit.op);
            }
        }

        #[test]
        fn a_release_waits_for_its_assets_before_a_single_install() {
            // `latest` names another release: the install must use the event's tag.
            let plan = plan_for(Op::Lookup, vec![Reply::Tag("v0.0.1")]);
            let run = sync_install(plan, Some(4));
            run.assert_installed("release");
            assert_eq!(run.gh_calls, 4, "{}", run.output);
            assert_eq!(
                run.output.matches("waiting for release").count(),
                1,
                "{}",
                run.output
            );
            assert_eq!(run.sleeps, ["15", "30", "60"], "{}", run.output);
            // The assets waited for are the ones install.sh then requests.
            if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
                let stem = format!("/screencomp-{TAG}-x86_64-unknown-linux-gnu");
                for (op, suffix) in [(Op::Archive, ".tar.gz"), (Op::Checksum, ".sha256")] {
                    let wanted = format!("{stem}{suffix}");
                    assert!(
                        run.hits
                            .iter()
                            .any(|hit| hit.op == op && hit.path.ends_with(&wanted)),
                        "{wanted}: {}",
                        run.output
                    );
                }
            }
            assert!(run.attempts(Op::Lookup).is_empty(), "{}", run.output);
            for op in [Op::Archive, Op::Checksum] {
                assert_eq!(run.attempts(op).len(), 1, "{op:?}: {}", run.output);
            }
        }

        #[test]
        fn a_release_whose_assets_never_arrive_skips_the_install_without_requesting_them() {
            let run = sync_install(Plan::new(), Some(usize::MAX >> 1));
            run.assert_skipped_install("release");
            assert_eq!(run.gh_calls, 8, "{}", run.output);
            assert_eq!(
                run.sleeps,
                ["15", "30", "60", "60", "60", "60", "60"],
                "{}",
                run.output
            );
            assert!(run.hits.is_empty(), "{}", run.output);
        }

        #[test]
        fn install_sh_still_runs_standalone_when_piped_to_sh() {
            archive();
            let server = start_server(Plan::new());
            let work = TempDir::new().unwrap();
            let dir = work.path().join("bin");
            let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/install.sh");
            let mut cmd = command("sh");
            cmd.args(["-s", "--", "--to"])
                .arg(&dir)
                .current_dir(work.path())
                .env_remove("SCREENCOMP_INSTALL_DOWNLOADER")
                .env("SCREENCOMP_INSTALL_GITHUB_URL", &server.url)
                .env(
                    "SCREENCOMP_INSTALL_GITHUB_API_URL",
                    format!("{}/api", server.url),
                )
                .stdin(std::fs::File::open(script).unwrap());
            let stdout_path = work.path().join("stdout");
            let stderr_path = work.path().join("stderr");
            let (status, _) = run_to_deadline(cmd, &stdout_path, &stderr_path);
            let stderr = std::fs::read_to_string(&stderr_path).unwrap();
            assert!(status.success(), "{stderr}");
            let version = command(dir.join("screencomp"))
                .arg("--version")
                .output()
                .unwrap();
            assert!(version.status.success(), "{stderr}");
        }

        /// Answers requests from `replies` (the last repeats), logging each.
        fn start_asset_server(
            replies: Vec<Reply>,
            body: Vec<u8>,
        ) -> (String, Arc<Mutex<Vec<Instant>>>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let hits = Arc::new(Mutex::new(Vec::new()));
            let server_hits = Arc::clone(&hits);
            let replies = Arc::new(replies);
            let body = Arc::new(body);
            std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let hits = Arc::clone(&server_hits);
                    let replies = Arc::clone(&replies);
                    let body = Arc::clone(&body);
                    std::thread::spawn(move || {
                        read_request(&mut stream);
                        let attempt = {
                            let mut hits = hits.lock().unwrap();
                            hits.push(Instant::now());
                            hits.len() - 1
                        };
                        match replies[attempt.min(replies.len() - 1)] {
                            Reply::Status(status) => respond(&mut stream, status, b"failure"),
                            Reply::Hang => {
                                let mut sink = [0_u8; 64];
                                while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
                            }
                            Reply::Truncated => {
                                let head = "HTTP/1.1 200 X\r\nContent-Length: 1024\r\nConnection: close\r\n\r\npartial";
                                let _ = stream.write_all(head.as_bytes());
                            }
                            Reply::Drop => drop(stream),
                            _ => respond(&mut stream, 200, &body),
                        }
                    });
                }
            });
            (url, hits)
        }

        fn command_path(name: &str) -> PathBuf {
            let found = command("bash")
                .args(["-c", &format!("command -v {name}")])
                .output()
                .unwrap();
            assert!(found.status.success(), "{name} is not on PATH");
            PathBuf::from(String::from_utf8_lossy(&found.stdout).trim())
        }

        /// The real cargo-binstall packed the way its release assets are.
        fn binstall_asset() -> Vec<u8> {
            static ASSET: OnceLock<Vec<u8>> = OnceLock::new();
            ASSET
                .get_or_init(|| {
                    require_binstall();
                    let dir = TempDir::new().unwrap();
                    let real = command_path("cargo-binstall");
                    std::fs::copy(real, dir.path().join("cargo-binstall")).unwrap();
                    let packed = dir.path().join("asset");
                    let status = if cfg!(target_os = "macos") {
                        command("zip")
                            .arg("-qj")
                            .arg(&packed)
                            .arg(dir.path().join("cargo-binstall"))
                            .status()
                    } else {
                        command("tar")
                            .arg("-czf")
                            .arg(&packed)
                            .arg("-C")
                            .arg(dir.path())
                            .arg("cargo-binstall")
                            .status()
                    };
                    assert!(status.unwrap().success());
                    let file = if cfg!(target_os = "macos") {
                        dir.path().join("asset.zip")
                    } else {
                        packed
                    };
                    std::fs::read(file).unwrap()
                })
                .clone()
        }

        struct Bootstrap {
            work: TempDir,
            hits: Vec<Instant>,
            success: bool,
            output: String,
            url: String,
            elapsed: Duration,
        }

        fn finish_bootstrap(
            cmd: Command,
            work: TempDir,
            url: String,
            hits: &Mutex<Vec<Instant>>,
        ) -> Bootstrap {
            let stdout_path = work.path().join("stdout");
            let stderr_path = work.path().join("stderr");
            let (status, elapsed) = run_to_deadline(cmd, &stdout_path, &stderr_path);
            Bootstrap {
                hits: hits.lock().unwrap().clone(),
                success: status.success(),
                output: format!(
                    "{}{}",
                    std::fs::read_to_string(&stdout_path).unwrap(),
                    std::fs::read_to_string(&stderr_path).unwrap()
                ),
                url,
                elapsed,
                work,
            }
        }

        fn scale_download(cmd: &mut Command) {
            cmd.env("SCREENCOMP_DOWNLOAD_ATTEMPT_TIMEOUT", "2")
                .env("SCREENCOMP_DOWNLOAD_RETRY_BASE_MS", "20")
                .env("SCREENCOMP_DOWNLOAD_RETRY_CAP_MS", "80");
        }

        /// Runs the real `just _ensure-tools` where only cargo-binstall is absent.
        fn ensure_tools(replies: Vec<Reply>) -> Bootstrap {
            ensure_tools_over(replies, None)
        }

        /// A `cargo-binstall` that only reports `version`.
        fn write_binstall_reporting(path: &Path, version: &str) {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("#!/bin/sh\necho {version}\n")).unwrap();
            make_executable(path);
        }

        /// The directories searched, in order, on a machine with cargo's own on PATH.
        fn contributor_path(work: &Path) -> String {
            let work = path_str(work);
            format!("{work}/tools:{work}/cargo-home/bin:/usr/bin:/bin")
        }

        /// `ensure_tools` where `installed`, a directory under the work directory and
        /// a version, is already there and cargo's bin directory is on PATH.
        fn ensure_tools_over(replies: Vec<Reply>, installed: Option<(&str, &str)>) -> Bootstrap {
            let (url, hits) = start_asset_server(replies, binstall_asset());
            let just = command_path("just");
            let work = TempDir::new().unwrap();
            let bin = work.path().join("tools");
            std::fs::create_dir(&bin).unwrap();
            std::os::unix::fs::symlink(just, bin.join("just")).unwrap();
            for tool in [
                "cargo-nextest",
                "cargo-llvm-cov",
                "cargo-deny",
                "cargo-machete",
            ] {
                let stub = bin.join(tool);
                std::fs::write(&stub, "#!/bin/sh\n").unwrap();
                make_executable(&stub);
            }
            let path = if let Some((dir, version)) = installed {
                write_binstall_reporting(&work.path().join(dir).join("cargo-binstall"), version);
                contributor_path(work.path())
            } else {
                format!("{}:/usr/bin:/bin", path_str(&bin))
            };
            let mut cmd = command("just");
            cmd.arg("_ensure-tools")
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("PATH", path)
                .env("CARGO_HOME", work.path().join("cargo-home"))
                .env("HOME", work.path())
                .env("SCREENCOMP_BINSTALL_RELEASE_URL", &url);
            scale_download(&mut cmd);
            finish_bootstrap(cmd, work, url, &hits)
        }

        impl Bootstrap {
            fn installed_binstall(&self) -> PathBuf {
                self.work.path().join("cargo-home/bin/cargo-binstall")
            }

            fn assert_bounded_failure(&self, context: &str) {
                assert!(!self.success, "{context}: {}", self.output);
                assert_eq!(self.hits.len(), MAX_ATTEMPTS, "{context}: {}", self.output);
                assert!(
                    self.output
                        .contains(&format!("failed after {MAX_ATTEMPTS} attempts"))
                        && self.output.contains(&self.url),
                    "{context}: {}",
                    self.output
                );
                let backoff: u64 = SCALED_DELAYS_MS.iter().sum();
                let limit =
                    Duration::from_millis(backoff) + Duration::from_secs(MAX_ATTEMPTS as u64 + 30);
                assert!(self.elapsed < limit, "{context}: {:?}", self.elapsed);
                for (index, delay_ms) in SCALED_DELAYS_MS.iter().enumerate() {
                    let gap = self.hits[index + 1] - self.hits[index];
                    assert!(
                        gap >= Duration::from_millis(*delay_ms),
                        "{context}: attempt gap {index} was {gap:?}"
                    );
                }
            }
        }

        #[test]
        fn ensure_tools_recovers_the_cargo_binstall_download() {
            for_each_transient(|reply| {
                let run = ensure_tools(vec![reply, reply, Reply::Valid]);
                assert!(run.success, "{reply:?}: {}", run.output);
                assert_eq!(run.hits.len(), 3, "{reply:?}");
                let version = command(run.installed_binstall())
                    .arg("-V")
                    .output()
                    .unwrap();
                assert!(version.status.success(), "{reply:?}: {}", run.output);
            });
        }

        #[test]
        fn ensure_tools_gives_up_on_a_persistent_cargo_binstall_failure() {
            for_each_transient(|reply| {
                let run = ensure_tools(vec![reply]);
                run.assert_bounded_failure(&format!("{reply:?}"));
                assert!(!run.installed_binstall().exists(), "{reply:?}");
            });
        }

        #[test]
        fn ensure_tools_stops_at_once_on_a_missing_cargo_binstall_asset() {
            let run = ensure_tools(vec![Reply::Status(404)]);
            assert!(!run.success, "{}", run.output);
            assert_eq!(run.hits.len(), 1, "{}", run.output);
            assert!(
                run.output.contains("download not found (HTTP 404)")
                    && run.output.contains(&run.url),
                "{}",
                run.output
            );
            assert!(!run.installed_binstall().exists());
        }

        #[test]
        fn ensure_tools_replaces_an_older_cargo_binstall() {
            // As text or as a decimal, 1.9 would sort above 1.22.
            for old in ["1.9.0", "1.21.9", "0.99.99"] {
                let run = ensure_tools_over(vec![Reply::Valid], Some(("cargo-home/bin", old)));
                assert!(run.success, "{old}: {}", run.output);
                assert_eq!(run.hits.len(), 1, "{old}: {}", run.output);
                let found = command("bash")
                    .args(["-c", "command -v cargo-binstall"])
                    .env("PATH", contributor_path(run.work.path()))
                    .output()
                    .unwrap();
                let found = PathBuf::from(String::from_utf8_lossy(&found.stdout).trim());
                assert_eq!(found, run.installed_binstall(), "{old}: {}", run.output);
                assert_eq!(check_binstall(&found), Ok(()), "{old}: {}", run.output);
            }
        }

        #[test]
        fn ensure_tools_leaves_a_supported_cargo_binstall_alone() {
            for version in [&min_binstall_version(), "1.22.1", "1.100.0", "2.0.0"] {
                let run = ensure_tools_over(vec![Reply::Valid], Some(("cargo-home/bin", version)));
                assert!(run.success, "{version}: {}", run.output);
                assert_eq!(run.hits.len(), 0, "{version}: {}", run.output);
                let kept = command(run.installed_binstall()).output().unwrap();
                assert_eq!(String::from_utf8_lossy(&kept.stdout).trim(), version);
            }
        }

        #[test]
        fn ensure_tools_names_an_older_cargo_binstall_that_still_comes_first() {
            let run = ensure_tools_over(vec![Reply::Valid], Some(("tools", "1.9.0")));
            assert!(!run.success, "{}", run.output);
            assert_eq!(check_binstall(&run.installed_binstall()), Ok(()));
            let winner = path_str(&run.work.path().join("tools/cargo-binstall"));
            assert!(
                run.output.contains(&format!("{winner} is older than"))
                    && run.output.contains("ACTION: remove"),
                "{}",
                run.output
            );
        }

        #[test]
        fn an_unsupported_cargo_binstall_sends_the_contributor_to_bootstrap() {
            let work = TempDir::new().unwrap();
            let stub = work.path().join("cargo-binstall");
            let missing = check_binstall(&stub).unwrap_err();
            assert!(missing.contains("run 'just bootstrap'"), "{missing}");
            write_binstall_reporting(&stub, "1.9.0");
            let old = check_binstall(&stub).unwrap_err();
            assert!(
                old.contains("'1.9.0'") && old.contains("run 'just bootstrap'"),
                "{old}"
            );
        }

        /// Runs `scripts/install-rustup.sh` as `setup.sh` does. The served
        /// rustup-init only records its arguments.
        fn install_rustup(replies: Vec<Reply>) -> (Bootstrap, PathBuf) {
            let work = TempDir::new().unwrap();
            let args_log = work.path().join("rustup-init-args");
            let body = format!("#!/bin/sh\necho \"$*\" >'{}'\n", path_str(&args_log));
            let (url, hits) = start_asset_server(replies, body.into_bytes());
            let mut cmd = command("bash");
            cmd.args(["scripts/install-rustup.sh", "-y", "--profile", "minimal"])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("RUSTUP_UPDATE_ROOT", &url);
            scale_download(&mut cmd);
            (finish_bootstrap(cmd, work, url, &hits), args_log)
        }

        #[test]
        fn the_rustup_install_recovers_and_runs_rustup_init() {
            for_each_transient(|reply| {
                let (run, args_log) = install_rustup(vec![reply, reply, Reply::Valid]);
                assert!(run.success, "{reply:?}: {}", run.output);
                assert_eq!(run.hits.len(), 3, "{reply:?}");
                assert_eq!(
                    std::fs::read_to_string(args_log).unwrap().trim(),
                    "-y --profile minimal",
                    "{reply:?}"
                );
            });
        }

        #[test]
        fn the_rustup_install_gives_up_without_running_anything() {
            for_each_transient(|reply| {
                let (run, args_log) = install_rustup(vec![reply]);
                run.assert_bounded_failure(&format!("{reply:?}"));
                assert!(!args_log.exists(), "{reply:?}");
            });
        }

        #[test]
        fn the_rustup_install_stops_at_once_on_a_404() {
            let (run, args_log) = install_rustup(vec![Reply::Status(404)]);
            assert!(!run.success, "{}", run.output);
            assert_eq!(run.hits.len(), 1, "{}", run.output);
            assert!(run.output.contains("download not found (HTTP 404)"));
            assert!(!args_log.exists());
        }

        #[test]
        fn binstall_backoff_stops_growing_at_its_cap() {
            let work = TempDir::new().unwrap();
            let (path, sleeps) = sleep_stub(work.path(), false);
            let bin = work.path().join("sleep-bin");
            let stub = bin.join("cargo-binstall");
            std::fs::write(
                &stub,
                "#!/bin/sh\necho 'Received status code 504 Gateway Timeout' >&2\nexit 94\n",
            )
            .unwrap();
            make_executable(&stub);
            let mut cmd = command("bash");
            cmd.args(["scripts/binstall.sh", "probe"])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("PATH", path)
                .env("SCREENCOMP_BINSTALL_RETRY_BASE_MS", "5000")
                .env("SCREENCOMP_BINSTALL_RETRY_CAP_MS", "7000");
            let stdout_path = work.path().join("stdout");
            let stderr_path = work.path().join("stderr");
            let (status, _) = run_to_deadline(cmd, &stdout_path, &stderr_path);
            assert_eq!(status.code(), Some(94));
            assert_eq!(read_lines(&sleeps), ["5.000", "7.000", "7.000"]);
        }

        #[test]
        fn an_attempt_that_exits_zero_when_stopped_still_counts_as_timed_out() {
            let work = TempDir::new().unwrap();
            let bin = work.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            let stub = bin.join("cargo-binstall");
            std::fs::write(
                &stub,
                "#!/bin/bash\ntrap 'exit 0' TERM\nwhile :; do /bin/sleep 0.05; done\n",
            )
            .unwrap();
            make_executable(&stub);
            let path = format!("{}:{}", path_str(&bin), std::env::var("PATH").unwrap());
            let mut cmd = command("bash");
            cmd.args(["scripts/binstall.sh", "probe"])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("PATH", path)
                .env("SCREENCOMP_BINSTALL_ATTEMPT_TIMEOUT", "1")
                .env("SCREENCOMP_BINSTALL_KILL_GRACE", "1")
                .env("SCREENCOMP_BINSTALL_RETRY_BASE_MS", "20")
                .env("SCREENCOMP_BINSTALL_RETRY_CAP_MS", "80");
            let stdout_path = work.path().join("stdout");
            let stderr_path = work.path().join("stderr");
            let (status, _) = run_to_deadline(cmd, &stdout_path, &stderr_path);
            let stderr = std::fs::read_to_string(&stderr_path).unwrap();
            assert_eq!(status.code(), Some(124), "{stderr}");
            assert!(stderr.contains("failed after 4 attempts"), "{stderr}");
        }

        #[test]
        fn a_descendant_that_ignores_term_is_killed_after_its_leader_exits() {
            let work = TempDir::new().unwrap();
            let bin = work.path().join("bin");
            std::fs::create_dir(&bin).unwrap();
            let pids = work.path().join("pids");
            // The leader exits on TERM; its child ignores TERM and keeps running.
            let stub = bin.join("cargo-binstall");
            std::fs::write(
                &stub,
                format!(
                    "#!/bin/bash\n\
                     ( trap '' TERM; echo \"$BASHPID\" >>'{pids}'; while :; do /bin/sleep 1; done ) &\n\
                     trap 'exit 1' TERM\n\
                     while :; do /bin/sleep 0.05; done\n",
                    pids = path_str(&pids)
                ),
            )
            .unwrap();
            make_executable(&stub);
            let path = format!("{}:{}", path_str(&bin), std::env::var("PATH").unwrap());
            let mut cmd = command("bash");
            cmd.args(["scripts/binstall.sh", "probe"])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .env("PATH", path)
                .env("SCREENCOMP_BINSTALL_ATTEMPT_TIMEOUT", "1")
                .env("SCREENCOMP_BINSTALL_KILL_GRACE", "2")
                .env("SCREENCOMP_BINSTALL_RETRY_BASE_MS", "20")
                .env("SCREENCOMP_BINSTALL_RETRY_CAP_MS", "80");
            let stdout_path = work.path().join("stdout");
            let stderr_path = work.path().join("stderr");
            let (status, elapsed) = run_to_deadline(cmd, &stdout_path, &stderr_path);
            let recorded = read_lines(&pids);
            let survivors: Vec<&String> = recorded
                .iter()
                .filter(|pid| {
                    command("kill")
                        .args(["-0", pid])
                        .stderr(std::process::Stdio::null())
                        .status()
                        .unwrap()
                        .success()
                })
                .collect();
            for pid in &survivors {
                let _ = command("kill").args(["-KILL", pid]).status();
            }
            assert_eq!(status.code(), Some(124));
            assert_eq!(recorded.len(), 4, "{recorded:?}");
            assert!(survivors.is_empty(), "still running: {survivors:?}");
            // Each attempt waited out its timeout and the grace before KILL.
            assert!(elapsed >= Duration::from_secs(4 * 3), "{elapsed:?}");
        }

        /// Every file whose shell performs this repository's own downloads.
        fn download_surfaces() -> Vec<(String, String)> {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
            let mut surfaces = vec![root.join(".github/workflows/release-plz.yml")];
            surfaces.push(root.join("justfile"));
            surfaces.push(root.join("scripts/setup.sh"));
            surfaces.push(root.join("scripts/install-cargo-binstall.sh"));
            surfaces.push(root.join("scripts/install-rustup.sh"));
            surfaces
                .into_iter()
                .map(|path| {
                    let text = std::fs::read_to_string(&path).unwrap();
                    (path_str(&path), text)
                })
                .collect()
        }

        #[test]
        fn workflows_and_recipes_only_download_through_the_retrying_mechanism() {
            let mut routed = 0;
            for (path, text) in download_surfaces() {
                for line in text.lines().map(str::trim) {
                    // `have curl` is setup.sh's prerequisite check, not a fetch.
                    if line.starts_with('#') || line.starts_with("have curl") {
                        continue;
                    }
                    assert!(
                        !line
                            .split_whitespace()
                            .any(|word| word == "curl" || word == "wget"),
                        "{path}: `{line}` bypasses scripts/download.sh"
                    );
                    assert!(
                        !line.contains("binstall --no-confirm")
                            || line.contains("bash scripts/binstall.sh --no-confirm"),
                        "{path}: `{line}` is not retried"
                    );
                    routed += usize::from(line.contains("bash scripts/download.sh"));
                }
            }
            // release-plz.yml 1, justfile 3, both bootstrap installers 1 each.
            assert_eq!(routed, 6);
            assert!(
                repo_file(".github/workflows/sync-demo.yml")
                    .contains("run: bash scripts/sync-demo-install.sh")
            );
        }
    }
}
