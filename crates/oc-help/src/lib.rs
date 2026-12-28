//! Windows components, notices, diagnosis and fixes.

mod dotnet;
mod fixes;
mod notices;
mod pattern;
mod privacy;
mod report;
mod runtimes;
mod start;
mod unity;

pub use dotnet::{has_dotnet, missing_dotnet};
pub use fixes::{apply, next_fix, setting_fixes, undo_all};
pub use notices::{Notice, notice_for, steam_notice};
pub use oc_model::Remedy as Fix;
pub use report::{About, Attempt, attempts, clean_log, job_report, report, runs_without_direct3d12, uses_direct3d12};
pub use runtimes::{MICROSOFT, Runtime, RuntimeStep, component_for, missing_runtimes, runtime};
pub use start::{remedy, said, start_failure};
pub use unity::unity_log;
