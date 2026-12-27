//! Every text the player reads.

use crate::update::Version;

pub const APP_NAME: &str = "Cartouche";

pub const UPDATE_INSTALL: &str = "Install";
pub const UPDATE_RETRY: &str = "Try again";

pub fn update_offered(version: Version) -> String {
    format!("Cartouche {version} is out.")
}

pub fn update_downloading(percent: u8) -> String {
    format!("Downloading the update: {percent}%")
}

pub fn update_installing(version: Version) -> String {
    format!("Installing Cartouche {version}…")
}

pub fn update_failed(version: Version) -> String {
    format!("Cartouche {version} could not be installed.")
}

pub fn get_the_betas(on: bool) -> &'static str {
    if on {
        "Get the betas: on"
    } else {
        "Get the betas: off"
    }
}
