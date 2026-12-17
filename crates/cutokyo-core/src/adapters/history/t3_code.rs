//! Where T3 Code keeps the sessions of the agents it runs.
//!
//! T3 Code starts the installed agents, and by default they write to their own folders.
//! Two cases do not: a Claude or Codex account with its own folder, named in T3 Code's
//! `settings.json`, and Antigravity, which T3 Code always gives a private profile. Only
//! the agents' own files are read. T3 Code's database changes too often to rely on.
//! Built from T3 Code 0.1.13.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;

/// Largest settings file read.
const MAX_SETTINGS_BYTES: u64 = 4 * 1024 * 1024;

/// Agent folders T3 Code set up, in the layout each agent uses.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct T3CodeFolders {
    /// Claude Code configuration directories of extra accounts.
    pub claude: Vec<PathBuf>,
    /// Codex homes of extra accounts.
    pub codex: Vec<PathBuf>,
    /// Antigravity profiles, one per account.
    pub antigravity: Vec<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    provider_instances: BTreeMap<String, Instance>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Instance {
    driver: String,
    config: Config,
    environment: Vec<Variable>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    home_path: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Variable {
    name: String,
    value: String,
}

/// Finds the folders below T3 Code's home (`~/.t3` unless `T3CODE_HOME` says otherwise).
/// Without T3 Code, or with settings it cannot read, there are none.
#[must_use]
pub fn folders(t3_home: &Path, user_home: &Path) -> T3CodeFolders {
    let data = t3_home.join("userdata");
    let mut found = T3CodeFolders::default();
    for instance in settings(&data.join("settings.json"))
        .provider_instances
        .into_values()
    {
        let (variable, folders) = match instance.driver.as_str() {
            "claudeAgent" => ("CLAUDE_CONFIG_DIR", &mut found.claude),
            "codex" => ("CODEX_HOME", &mut found.codex),
            _ => continue,
        };
        // The account's folder setting replaces the variable when both are set.
        let named = Some(instance.config.home_path)
            .filter(|path| !path.trim().is_empty())
            .or_else(|| {
                instance
                    .environment
                    .into_iter()
                    .find(|entry| entry.name == variable)
                    .map(|entry| entry.value)
            });
        if let Some(path) = named.and_then(|path| expand(path.trim(), user_home)) {
            folders.push(path);
        }
    }
    if let Ok(profiles) = fs::read_dir(data.join("providers/antigravity")) {
        found.antigravity = profiles
            .flatten()
            .map(|profile| profile.path().join("antigravity-acp"))
            .filter(|profile| profile.is_dir())
            .collect();
        found.antigravity.sort();
    }
    found
}

fn settings(path: &Path) -> Settings {
    fs::metadata(path)
        .ok()
        .filter(|metadata| metadata.is_file() && metadata.len() <= MAX_SETTINGS_BYTES)
        .and_then(|_| fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Expands `~` the way T3 Code does. A relative path depends on where T3 Code started, so
/// it names no folder here.
fn expand(path: &str, user_home: &Path) -> Option<PathBuf> {
    let expanded = match path.strip_prefix('~') {
        Some("") => user_home.to_path_buf(),
        Some(rest) if rest.starts_with(['/', '\\']) => user_home.join(&rest[1..]),
        _ => PathBuf::from(path),
    };
    expanded.is_absolute().then_some(expanded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_with_their_own_folder_and_antigravity_profiles_are_found()
    -> Result<(), Box<dyn std::error::Error>> {
        let home = tempfile::tempdir()?;
        let data = home.path().join(".t3/userdata");
        let profile = data.join("providers/antigravity/ab12/antigravity-acp");
        fs::create_dir_all(&profile)?;
        fs::write(
            data.join("settings.json"),
            r#"{"theme":"x","providerInstances":{
                "claudeAgent":{"driver":"claudeAgent","enabled":true,"config":{"binaryPath":"claude"}},
                "work":{"driver":"claudeAgent","config":{"homePath":" ~/.claude-work "}},
                "codex2":{"driver":"codex","environment":[{"name":"CODEX_HOME","value":"~/.codex-two","sensitive":false}]},
                "relative":{"driver":"codex","config":{"homePath":"somewhere"}},
                "agy":{"driver":"antigravity","config":{"binaryPath":"agy"}}}}"#,
        )?;
        assert_eq!(
            folders(&home.path().join(".t3"), home.path()),
            T3CodeFolders {
                claude: vec![home.path().join(".claude-work")],
                codex: vec![home.path().join(".codex-two")],
                antigravity: vec![profile],
            }
        );
        fs::write(data.join("settings.json"), "not json")?;
        let broken = folders(&home.path().join(".t3"), home.path());
        assert!(broken.claude.is_empty() && broken.antigravity.len() == 1);
        assert_eq!(
            folders(&home.path().join("none"), home.path()),
            T3CodeFolders::default()
        );
        Ok(())
    }
}
