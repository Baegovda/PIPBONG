//! Grayscale and BGR template matching.
//!
//! Scores come from OpenCV `TM_CCOEFF_NORMED`. Selection follows `ImageMatcher`:
//! the strongest peak may sit below the threshold, while the full list keeps only
//! hits that clear it, suppresses a needle-sized neighborhood, and prefers the
//! top-left box when boxes overlap.

mod image_file;
mod matcher;

pub use image_file::{read_first_bgr, write_solid_png};
pub use matcher::{
    dedupe_overlapping_top_left_first, find_all, find_all_bgr, find_peak, find_peak_bgr,
    is_effectively_grayscale, match_options_for_capture, mean_channel_spread, meets_threshold,
    region_is_grayscale, resized_gray, scale_factors, to_gray, BgrImage, GrayImage, MatchHit,
    MatchOptions, VisionError,
};
