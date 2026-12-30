//! The releases on GitHub, read as anyone reads them: no token, nothing about the player.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::http::Uri;
use ureq::tls::TlsConfig;
use ureq::{Agent, ResponseExt};

use super::Version;

/// A version to install: its file for this system, and the sum GitHub gives for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct Listed {
    tag_name: String,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    /// `sha256:<hexadecimal>`.
    digest: Option<String>,
}

/// The highest version above `installed` in GitHub's list, the betas only when they are wanted.
/// What is not a version, or has no file for this system (the one whose name ends with `suffix`)
/// with its sum, is passed over.
pub fn newest(
    installed: Version,
    betas: bool,
    suffix: &str,
    list: &str,
) -> Result<Option<Release>, String> {
    let list: Vec<Listed> = serde_json::from_str(list).map_err(|error| error.to_string())?;
    let releases = list.into_iter().filter(|listed| !listed.draft);
    Ok(releases
        .filter_map(|listed| {
            let version: Version = listed.tag_name.strip_prefix('v')?.parse().ok()?;
            let name = format!("cartouche-{version}{suffix}");
            let file = listed.assets.into_iter().find(|asset| asset.name == name)?;
            Some(Release {
                version,
                url: file.browser_download_url,
                size: file.size,
                sha256: file.digest?.strip_prefix("sha256:")?.to_owned(),
            })
        })
        .filter(|release| release.version > installed && (betas || !release.version.is_beta()))
        .max_by_key(|release| release.version))
}

/// A server that says nothing for that long has stalled. The whole download has no limit: a slow
/// connection takes the time it needs.
pub const SILENCE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });

/// Follows no address that is not encrypted, unless the list itself is a test's.
pub fn agent(list: &str) -> Agent {
    #[expect(
        deprecated,
        reason = "ring has no post-quantum exchange, and what is fetched here is public"
    )]
    let ring = Arc::new(rustls::crypto::ring::default_provider());
    let tls = TlsConfig::builder().unversioned_rustls_crypto_provider(ring);
    Agent::config_builder()
        .tls_config(tls.build())
        .https_only(list.starts_with("https:"))
        .user_agent("Cartouche")
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_per_read(Some(SILENCE))
        .build()
        .into()
}

pub fn list(agent: &Agent, address: &str) -> Result<String, String> {
    let get = agent
        .get(address)
        .header("Accept", "application/vnd.github+json");
    let mut answer = get.call().map_err(|error| error.to_string())?;
    let body = answer.body_mut().read_to_string();
    body.map_err(|error| error.to_string())
}

/// Whether `file` is the release's, whole and unchanged.
pub fn is_whole(release: &Release, file: &Path) -> bool {
    let sum = || -> io::Result<String> {
        let mut sum = Sha256::new();
        io::copy(&mut File::open(file)?, &mut sum)?;
        Ok(hexadecimal(sum))
    };
    sum().is_ok_and(|sum| sum == release.sha256)
}

/// Where the files of our releases are.
const FILES: &str = "https://github.com/KristenJestin/cartouche/releases/download/";

/// Whether GitHub itself sent the answer: it keeps the files of the releases on another name.
fn is_github(address: &Uri) -> bool {
    let host = address.host().unwrap_or_default();
    host == "github.com" || host.ends_with(".githubusercontent.com")
}

/// Downloads the release's file. `file` only ever holds the whole one: what is cut, too long or
/// changed on the way is thrown away. `progress` is given percentages.
pub fn download(
    agent: &Agent,
    release: &Release,
    file: &Path,
    mut progress: impl FnMut(u8),
) -> Result<(), String> {
    // The address may come from the file that remembers the offer, which anyone can write.
    let checks = agent.config().https_only();
    if checks && !release.url.starts_with(FILES) {
        return Err("this address is not one of our releases".to_owned());
    }
    let get = agent.get(&release.url).call();
    let answer = get.map_err(|error| error.to_string())?;
    if checks && !is_github(answer.get_uri()) {
        return Err("GitHub led somewhere else".to_owned());
    }
    // One byte more than expected is enough to know that it is another file.
    let mut body = answer.into_body().into_reader().take(release.size + 1);
    let part = file.with_extension("part");
    let mut save = || -> io::Result<String> {
        let mut out = File::create(&part)?;
        let (mut sum, mut done) = (Sha256::new(), 0_u64);
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = body.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            out.write_all(&buffer[..read])?;
            sum.update(&buffer[..read]);
            done += read as u64;
            progress((done * 100 / release.size.max(1)).min(100) as u8);
        }
        out.sync_all()?;
        Ok(hexadecimal(sum))
    };
    let result = match save() {
        Ok(sum) if sum == release.sha256 => {
            fs::rename(&part, file).map_err(|error| error.to_string())
        }
        Ok(_) => Err("the file received is not the release's".to_owned()),
        Err(error) => Err(error.to_string()),
    };
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

fn hexadecimal(sum: Sha256) -> String {
    format!("{:x}", sum.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_comes_from_github_only() {
        let from = |address: &str| is_github(&address.parse().unwrap());
        assert!(from("https://github.com/a/b"));
        assert!(from("https://release-assets.githubusercontent.com/a?b=c"));
        assert!(!from("https://github.com.example.org/a"));
        assert!(!from("https://notgithubusercontent.com/a"));
        assert!(!from("https://example.org/github.com"));
    }

    #[test]
    fn an_offer_written_by_someone_else_is_not_downloaded() {
        let folder = tempfile::tempdir().unwrap();
        let agent = agent(crate::update::RELEASES);
        for url in [
            "https://github.com/somebody/cartouche/releases/download/v9.0.0/x",
            "http://127.0.0.1:9/x",
        ] {
            let release = Release {
                version: "9.0.0".parse().unwrap(),
                url: url.to_owned(),
                size: 1,
                sha256: String::new(),
            };
            let error = download(&agent, &release, &folder.path().join("x"), |_| {});
            assert_eq!(
                error,
                Err("this address is not one of our releases".to_owned())
            );
        }
    }
}
