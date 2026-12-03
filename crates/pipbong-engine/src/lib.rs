//! Workflow execution with the same control flow as `WorkflowRunner`.
//! Screen capture and Win32 input stay behind [`Platform`].
//! Supplied gray or BGR pixels are matched with `pipbong-vision`.
//! A later search skips an already used hit only when another distinct copy exists.
//! Color templates reject a grayscale region; Grayscale mode rejects a saturated one.

mod blocks;
mod context;
mod platform;
mod runner;

pub use context::{ProgressKind, RunContext, RunEvent};
pub use platform::{ClickCommand, FindResult, ImageFindSources, KeyCommand, Platform, TextUnit};
pub use runner::{run, RunResult};
