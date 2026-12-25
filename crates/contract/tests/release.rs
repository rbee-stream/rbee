//! .github/workflows/release.yml builds and publishes what a hive expects in a release.

use rbee_contract::{Backend, Build, RELEASED_BUILDS};
use std::collections::BTreeSet;

const WORKFLOW: &str = include_str!("../../../.github/workflows/release.yml");

/// The value of `name` in a line `- { platform: linux, arch: x86_64, ... }`
fn field<'a>(line: &'a str, name: &str) -> &'a str {
    let fields = line.trim_matches(['-', ' ', '{', '}']).split(',');
    let mut values = fields.filter_map(|field| field.trim().split_once(": "));
    values.find(|(found, _)| *found == name).unwrap_or_else(|| panic!("no {name} in {line}")).1
}

fn matrix() -> Vec<&'static str> {
    WORKFLOW.lines().map(str::trim).filter(|line| line.starts_with("- { platform:")).collect()
}

fn archives<'a>(builds: impl Iterator<Item = &'a Build>) -> BTreeSet<String> {
    builds.map(Build::archive).collect()
}

#[test]
fn the_workflow_builds_the_released_workers() {
    let archive = |line| {
        let [os, arch, worker] = ["platform", "arch", "worker"].map(|name| field(line, name));
        format!("llm-worker-rbee-{os}-{arch}-{worker}.tar.gz")
    };
    let built: BTreeSet<String> = matrix().into_iter().map(archive).collect();
    assert_eq!(built, archives(RELEASED_BUILDS.iter().filter(|build| build.backend != Backend::Cuda)));
    let for_avx2 = matrix().into_iter().filter(|line| line.contains("worker_cpu: x86-64-v3")).map(archive);
    assert_eq!(for_avx2.collect::<BTreeSet<_>>(), archives(RELEASED_BUILDS.iter().filter(|build| build.avx2)));

    let cuda: Vec<&Build> = RELEASED_BUILDS.iter().filter(|build| build.backend == Backend::Cuda).collect();
    let [cuda] = cuda[..] else { panic!("the workflow has one job for CUDA: {cuda:?}") };
    assert!(WORKFLOW.contains(&format!("tar -czf dist/{} ", cuda.archive())));
    let (major, minor) = cuda.min_compute.unwrap();
    assert!(WORKFLOW.contains(&format!("CUDA_COMPUTE_CAP: '{major}{minor}'")));
}

#[test]
fn a_release_has_every_file() {
    let list = WORKFLOW.split("FILES: >-\n").nth(1).unwrap();
    let files: BTreeSet<String> =
        list.lines().map(str::trim).take_while(|line| line.ends_with(".tar.gz")).map(str::to_string).collect();
    let mut expected = archives(RELEASED_BUILDS.iter());
    expected.extend(matrix().into_iter().map(|line| format!("rbee-{}-{}.tar.gz", field(line, "platform"), field(line, "arch"))));
    assert_eq!(files, expected);
    // Their steps download them from there.
    assert!(WORKFLOW.contains("cp install.sh deploy/systemd/*.service dist/\n"));
    assert!(WORKFLOW.contains("sha256sum $FILES install.sh *.service > SHA256SUMS"));
    assert!(WORKFLOW.contains("\n            dist/*.service\n"));
}
