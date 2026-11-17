#[allow(dead_code)]
mod media;

use miiru_shared::{MiningCaptureRequest, MiningCaptureResponse};

/// Architecture stub for Milestone 2 (built-in asbplayer-style Anki audio/screenshot mining).
/// Separating this module now establishes the media capture & AnkiConnect contract without
/// coupling it to the torrent streaming or subtitle subsystems.
#[allow(dead_code)]
pub trait MiningBackend: Send + Sync {
    fn is_ready(&self) -> bool;
    fn capture_preview(&self, req: &MiningCaptureRequest) -> MiningCaptureResponse;
}

pub struct PlannedAsbMiningBackend;

impl MiningBackend for PlannedAsbMiningBackend {
    fn is_ready(&self) -> bool {
        false
    }

    fn capture_preview(&self, _req: &MiningCaptureRequest) -> MiningCaptureResponse {
        MiningCaptureResponse {
            implemented: false,
            message: "Built-in asbplayer audio/screenshot capture is scheduled for Milestone 2 (see README.md Roadmap).".to_string(),
            note: None,
        }
    }
}
