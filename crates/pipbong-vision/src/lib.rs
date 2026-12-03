//! Grayscale template matching.
//!
//! Scores come from OpenCV `TM_CCOEFF_NORMED`. Selection follows `ImageMatcher`:
//! the strongest peak may sit below the threshold, while the full list keeps only
//! hits that clear it, suppresses a needle-sized neighborhood, and prefers the
//! top-left box when boxes overlap.

mod matcher;

pub use matcher::{
    dedupe_overlapping_top_left_first, find_all, find_peak, meets_threshold, scale_factors,
    GrayImage, MatchHit, MatchOptions, VisionError,
};
