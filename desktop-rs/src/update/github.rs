//! Picking the update among the GitHub Releases: the newest published release with this
//! app's installer (`Janja-rs-Setup-<version>.exe`) and GitHub's hash of it.

use semver::Version;
use serde_json::Value;

const ASSET_PREFIX: &str = "Janja-rs-Setup-";
const ASSET_SUFFIX: &str = ".exe";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub version: Version,
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: Vec<u8>,
}

fn hex(text: &str) -> Option<Vec<u8>> {
    if text.len() != 64 {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).ok())
        .collect()
}

fn installer_of(asset: &Value) -> Option<Found> {
    let name = asset["name"].as_str()?;
    let version = name
        .strip_prefix(ASSET_PREFIX)?
        .strip_suffix(ASSET_SUFFIX)?;
    let sha256 = hex(asset["digest"].as_str()?.strip_prefix("sha256:")?)?;
    let url = asset["browser_download_url"].as_str()?;
    if !url.starts_with("https://github.com/") {
        return None;
    }
    Some(Found {
        version: Version::parse(version).ok()?,
        name: name.to_owned(),
        url: url.to_owned(),
        size: asset["size"].as_u64().unwrap_or(0),
        sha256,
    })
}

/// The newest installer newer than `current`, among published, final releases.
pub fn newest(releases: &Value, current: &Version) -> Option<Found> {
    releases
        .as_array()?
        .iter()
        .filter(|release| release["draft"] != true && release["prerelease"] != true)
        .filter_map(|release| release["assets"].as_array())
        .flatten()
        .filter_map(installer_of)
        .filter(|found| &found.version > current)
        .max_by(|a, b| a.version.cmp(&b.version))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn asset(name: &str) -> Value {
        json!({
            "name": name,
            "size": 1000,
            "digest": format!("sha256:{HASH}"),
            "browser_download_url": format!("https://github.com/IagoFreire/share-screen/releases/download/x/{name}"),
        })
    }

    #[test]
    fn picks_the_newest_installer_of_this_app() {
        let releases = json!([
            { "assets": [asset("Janja-Setup-0.18.0.exe")] },
            { "assets": [asset("Janja-rs-Setup-0.18.0.exe")] },
            { "assets": [asset("Janja-rs-Setup-0.19.1.exe")], "prerelease": true },
            { "assets": [asset("Janja-rs-Setup-0.20.0.exe")], "draft": true },
            { "assets": [asset("Janja-rs-Setup-0.17.5.exe")] },
        ]);
        let found = newest(&releases, &Version::new(0, 17, 0)).unwrap();
        assert_eq!(found.version, Version::new(0, 18, 0));
        assert_eq!(found.name, "Janja-rs-Setup-0.18.0.exe");
        assert_eq!(found.sha256.len(), 32);
        assert_eq!(found.sha256[0], 0x01);
    }

    #[test]
    fn nothing_newer_is_nothing() {
        let releases = json!([{ "assets": [asset("Janja-rs-Setup-0.17.0.exe")] }]);
        assert_eq!(newest(&releases, &Version::new(0, 17, 0)), None);
    }

    #[test]
    fn skips_an_installer_without_a_hash_or_from_elsewhere() {
        let mut unhashed = asset("Janja-rs-Setup-0.18.0.exe");
        unhashed["digest"] = Value::Null;
        let mut elsewhere = asset("Janja-rs-Setup-0.19.0.exe");
        elsewhere["browser_download_url"] = json!("https://example.com/x.exe");
        let releases = json!([{ "assets": [unhashed, elsewhere] }]);
        assert_eq!(newest(&releases, &Version::new(0, 17, 0)), None);
    }
}
