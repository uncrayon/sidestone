//! KataGo for Sidestone: installing it, running it, asking it about positions, and playing like a
//! person of a given rank. Scores, winrates and ownership are always Black's.
mod analysis;
mod assets;
mod download;
mod host;
mod opponent;
mod pace;
mod process;

pub use analysis::{Ask, FIRST_VISITS, Judged, Priority, QUICK_VISITS, move_loss};
pub use assets::{EngineAsset, Included, Kind, Role};
pub use host::{DownloadProgress, DownloadState, Engine, EngineSettings, EngineState, EngineStatus};
pub use opponent::{Action, Choice, FinalScore, Level};
pub use pace::{Judging, Pace};

/// Every message is written for the person using the app.
#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    /// Something has to be installed or chosen first.
    #[error("{0}")]
    Missing(String),
    /// The engine can't read this position.
    #[error("The engine can't read this position: {0}")]
    Position(String),
    /// The engine doesn't start or keeps stopping. `Engine::restart` tries again.
    #[error("{0}")]
    Failed(String),
    #[error("Cancelled")]
    Cancelled,
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
