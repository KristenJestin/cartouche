//! What RomM 5.5 writes, as its source says it (`backend/endpoints/responses`), limited to what is
//! read here. These types stay in this crate.

use serde::Deserialize;

/// `GET /api/heartbeat`. No other server answers this.
#[derive(Deserialize)]
pub struct Heartbeat {
    #[serde(rename = "SYSTEM")]
    pub _system: System,
}

#[derive(Deserialize)]
pub struct System {
    #[serde(rename = "VERSION")]
    pub _version: String,
}

/// `POST /api/auth/device/init`.
#[derive(Deserialize)]
pub struct Started {
    pub device_code: String,
    pub user_code: String,
    pub verification_path_complete: String,
    /// In seconds.
    pub expires_in: u64,
    /// In seconds.
    pub interval: u64,
}

/// `POST /api/auth/device/token`, once the player said yes.
#[derive(Deserialize)]
pub struct Token {
    pub access_token: String,
    pub device_id: String,
    /// The player may have taken some out.
    #[serde(default)]
    pub scopes: Vec<String>,
}

/// `GET /api/users/me`. Only what never changes: a player may take another name.
#[derive(Deserialize)]
pub struct User {
    pub id: u64,
    pub created_at: String,
}

/// Every refusal.
#[derive(Deserialize)]
pub struct Detail {
    pub detail: String,
}

/// One of `GET /api/platforms`.
#[derive(Deserialize)]
pub struct Platform {
    pub id: u64,
    pub slug: String,
}

/// `GET /api/roms`.
#[derive(Deserialize)]
pub struct Page {
    pub items: Vec<Rom>,
}

#[derive(Deserialize)]
pub struct Rom {
    pub id: u64,
    pub name: Option<String>,
    pub fs_name: String,
    pub fs_name_no_ext: String,
    pub path_cover_large: Option<String>,
    /// The regions its file name says, such as `Europe`.
    #[serde(default)]
    pub regions: Vec<String>,
    pub updated_at: Option<String>,
    /// What two of the providers found. `{}` when one found nothing.
    pub launchbox_metadata: Option<Launchbox>,
    pub ss_metadata: Option<ScreenScraper>,
    #[serde(default)]
    pub missing_from_fs: bool,
    #[serde(default)]
    pub is_physical: bool,
    #[serde(default)]
    pub files: Vec<File>,
}

#[derive(Deserialize)]
pub struct Launchbox {
    pub images: Option<Vec<Image>>,
}

#[derive(Deserialize)]
pub struct Image {
    pub url: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub region: Option<String>,
}

#[derive(Deserialize)]
pub struct ScreenScraper {
    /// Among the server's own files.
    pub logo_path: Option<String>,
}

/// `GET /api/roms/<id>`: a 404 when it is gone.
#[derive(Deserialize)]
pub struct Known {
    #[serde(default)]
    pub missing_from_fs: bool,
}

#[derive(Deserialize)]
pub struct File {
    pub id: u64,
    pub file_name: String,
    pub full_path: String,
    pub file_size_bytes: u64,
    pub sha1_hash: Option<String>,
    /// What an archive holds, when RomM could read it.
    pub archive_members: Option<Vec<Member>>,
    pub category: Option<String>,
    #[serde(default)]
    pub missing_from_fs: bool,
}

#[derive(Deserialize)]
pub struct Member {
    pub name: String,
    pub sha1_hash: Option<String>,
}

/// One of `GET /api/saves`, or of `GET /api/states`, which names no device.
#[derive(Deserialize)]
pub struct Save {
    pub id: u64,
    pub file_name: String,
    pub file_size_bytes: u64,
    pub updated_at: String,
    #[serde(default)]
    pub missing_from_fs: bool,
    /// The md5 of its bytes, or something else when it is a zip.
    pub content_hash: Option<String>,
    pub emulator: Option<String>,
    /// Of a state: the libretro core that wrote it.
    #[serde(default)]
    pub core: Option<String>,
    pub origin_device_id: Option<String>,
    #[serde(default)]
    pub device_syncs: Vec<DeviceSync>,
}

#[derive(Deserialize)]
pub struct DeviceSync {
    pub device_id: String,
    pub device_name: Option<String>,
}

/// One of `GET /api/devices`.
#[derive(Deserialize)]
pub struct Device {
    pub id: String,
    pub name: Option<String>,
}
