//! The releases on GitHub, read as anyone reads them: no token, nothing about the player.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::Agent;
use ureq::tls::TlsConfig;

use super::Version;

/// A version to install: its APK, and the sum GitHub gives for it.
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
/// What is not a version, or has no APK with its sum, is passed over.
pub fn newest(installed: Version, betas: bool, list: &str) -> Result<Option<Release>, String> {
    let list: Vec<Listed> = serde_json::from_str(list).map_err(|error| error.to_string())?;
    let releases = list.into_iter().filter(|listed| !listed.draft);
    Ok(releases
        .filter_map(|listed| {
            let version: Version = listed.tag_name.strip_prefix('v')?.parse().ok()?;
            let name = format!("cartouche-{version}.apk");
            let apk = listed.assets.into_iter().find(|asset| asset.name == name)?;
            Some(Release {
                version,
                url: apk.browser_download_url,
                size: apk.size,
                sha256: apk.digest?.strip_prefix("sha256:")?.to_owned(),
            })
        })
        .filter(|release| release.version > installed && (betas || !release.version.is_beta()))
        .max_by_key(|release| release.version))
}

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

/// Whether `file` is the release's APK, whole and unchanged.
pub fn is_whole(release: &Release, file: &Path) -> bool {
    let sum = || -> io::Result<String> {
        let mut sum = Sha256::new();
        io::copy(&mut File::open(file)?, &mut sum)?;
        Ok(hexadecimal(sum))
    };
    sum().is_ok_and(|sum| sum == release.sha256)
}

/// Downloads the release's APK. `file` only ever holds the whole one: what is cut, too long or
/// changed on the way is thrown away. `progress` is given percentages.
pub fn download(
    agent: &Agent,
    release: &Release,
    file: &Path,
    mut progress: impl FnMut(u8),
) -> Result<(), String> {
    let get = agent.get(&release.url).call();
    // One byte more than expected is enough to know that it is another file.
    let mut body = get
        .map_err(|error| error.to_string())?
        .into_body()
        .into_reader()
        .take(release.size + 1);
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
