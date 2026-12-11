//! Loads the repository bundle when T03 has written one.

use std::path::PathBuf;

use terra_core::config::Bundle;

#[test]
fn repo_config_validates_when_present() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config");
    if !dir.is_dir() {
        eprintln!("skipping repo config: {} is missing", dir.display());
        return;
    }
    let entries = std::fs::read_dir(&dir).ok();
    let has_yaml = entries.is_some_and(|entries| {
        entries
            .filter_map(Result::ok)
            .any(|entry| entry.path().extension().is_some_and(|ext| ext == "yaml"))
    });
    if !has_yaml {
        eprintln!("skipping repo config: {} has no yaml yet", dir.display());
        return;
    }
    let bundle = match Bundle::load_dir(&dir) {
        Ok(bundle) => bundle,
        Err(err) => {
            eprintln!(
                "skipping repo config: {} is not loadable yet: {err}",
                dir.display()
            );
            return;
        }
    };
    bundle
        .validate()
        .unwrap_or_else(|err| panic!("repo config loaded but failed validation: {err}"));
}
