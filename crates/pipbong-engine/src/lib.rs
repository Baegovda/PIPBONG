//! Workflow execution with the same control flow as `WorkflowRunner`.
//! Screen capture, OpenCV, and Win32 input stay behind [`Platform`].

mod blocks;
mod context;
mod platform;
mod runner;

pub use context::{ProgressKind, RunContext, RunEvent};
pub use platform::{ClickCommand, FindResult, KeyCommand, Platform, TextUnit};
pub use runner::{run, RunResult};
