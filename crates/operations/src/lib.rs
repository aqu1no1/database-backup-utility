mod cancellation;
mod error;
mod output;
mod progress;
mod replacement;

pub mod archive;
pub mod connection;
pub mod desktop;
pub mod jobs;
pub mod keychain;
pub mod mongo;
pub mod mysql;
pub mod notifications;
pub mod postgres;
pub mod remotes;
pub mod scheduler;
pub mod schedules;
pub mod sealing;
pub mod sqlite;
pub mod verification;

pub use cancellation::Cancellation;
pub use error::{ErrorCode, OperationError, describe};
pub use output::{commit, default_output_dir, open_target, timestamp};
pub use progress::{Progress, ProgressSink, Stage};

pub const TOOL_NAME: &str = "database-backup";
