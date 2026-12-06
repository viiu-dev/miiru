use serde::{Deserialize, Serialize};

pub const AIRPLANE_ID: &str = "airplane-player";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstalledPlugin {
    pub id: String,
    pub version: String,
    pub configured: bool,
}
