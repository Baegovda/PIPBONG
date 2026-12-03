//! Feature groups, project moves, and the project JSON those features save.
//!
//! Group membership stays contiguous after every user mutation. `repair_on_load`
//! is the only repair that runs while reading a project. JSON keeps the C++
//! omission rules: default fields stay out of the file, and legacy aliases
//! (`Toggle`, `Comment`) load as the current values.

mod document;
mod feature;
mod group;
mod mutation;
mod project;
mod workflow;

pub use document::{project_from_str, project_to_string, LoadOptions};
pub use feature::Feature;
pub use group::FeatureGroup;
pub use mutation::FeatureGroupMutation;
pub use project::Project;
pub use workflow::TargetFrame;
pub use workflow::{
    Block, ClickBlock, ImageFindBlock, KeyPressBlock, LoopRegion, Region, TextBlock, WaitBlock,
    Workflow,
};
