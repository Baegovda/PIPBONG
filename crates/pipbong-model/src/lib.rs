//! Feature groups and the project moves they depend on.
//!
//! Group membership stays contiguous after every user mutation. `repair_on_load`
//! is the only repair that runs while reading a project.

mod feature;
mod group;
mod mutation;
mod project;

pub use feature::Feature;
pub use group::FeatureGroup;
pub use mutation::FeatureGroupMutation;
pub use project::Project;
