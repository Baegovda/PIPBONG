use opencv::core::{no_array, Mat, MatTraitConst, Point, Rect, Scalar, Size};
use opencv::imgproc::{self, FILLED, INTER_AREA, INTER_LINEAR, TM_CCOEFF_NORMED};
use opencv::prelude::MatTraitConstManual;

const SCALE_EPSILON: f64 = 1e-6;
const THRESHOLD_EPSILON: f64 = 1e-4;
const COARSE_HAYSTACK_PIXELS: i64 = 921_600;
const COARSE_NEEDLE_PIXELS: i64 = 4_096;
const COARSE_MIN_CONFIDENCE: f64 = 0.35;

#[derive(Debug)]
pub enum VisionError {
    BadImage,
    OpenCv(opencv::Error),
}

#[derive(Clone, Debug)]
pub struct GrayImage {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

impl GrayImage {
    pub fn new(width: i32, height: i32, pixels: Vec<u8>) -> Result<Self, VisionError> {
        if width < 0 || height < 0 || pixels.len() != (width as usize) * (height as usize) {
            return Err(VisionError::BadImage);
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn filled(width: i32, height: i32, value: u8) -> Result<Self, VisionError> {
        Self::new(
            width,
            height,
            vec![value; (width as usize) * (height as usize)],
        )
    }

    pub fn paste(&mut self, needle: &GrayImage, x: i32, y: i32) {
        for row in 0..needle.height {
            let src = (row * needle.width) as usize;
            let dst_y = y + row;
            if dst_y < 0 || dst_y >= self.height {
                continue;
            }
            for col in 0..needle.width {
                let dst_x = x + col;
                if dst_x < 0 || dst_x >= self.width {
                    continue;
                }
                let dst = (dst_y * self.width + dst_x) as usize;
                self.pixels[dst] = needle.pixels[src + col as usize];
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct MatchOptions {
    pub threshold: f64,
    pub multi_scale: bool,
    pub min_scale: f64,
    pub max_scale: f64,
    pub reference_scale: f64,
    pub resolution_compensate: bool,
}

impl Default for MatchOptions {
    fn default() -> Self {
        Self {
            threshold: 0.85,
            multi_scale: false,
            min_scale: 0.9,
            max_scale: 1.1,
            reference_scale: 1.0,
            resolution_compensate: false,
        }
    }
}

const RESOLUTION_SCALE_TOLERANCE: f64 = 0.005;
const MIN_MATCH_SCALE: f64 = 0.1;
const MAX_MATCH_SCALE: f64 = 4.0;

/// `TemplateCaptureMetadata::matchOptionsForTemplate`.
///
/// A missing size, an axis outside 0.1–4, or both axes within half a percent of
/// 1 keeps `base`. Otherwise the search center is the geometric mean of the two
/// axis ratios. A block that is not already multi-scale searches that one scale.
/// A multi-scale block multiplies its band by the center and clamps it.
pub fn match_options_for_capture(
    base: &MatchOptions,
    capture_width: i32,
    capture_height: i32,
    current_width: i32,
    current_height: i32,
) -> MatchOptions {
    if capture_width <= 0 || capture_height <= 0 || current_width <= 0 || current_height <= 0 {
        return base.clone();
    }
    let scale_x = f64::from(current_width) / f64::from(capture_width);
    let scale_y = f64::from(current_height) / f64::from(capture_height);
    if scale_x < MIN_MATCH_SCALE
        || scale_y < MIN_MATCH_SCALE
        || scale_x > MAX_MATCH_SCALE
        || scale_y > MAX_MATCH_SCALE
    {
        return base.clone();
    }
    if (scale_x - 1.0).abs() < RESOLUTION_SCALE_TOLERANCE
        && (scale_y - 1.0).abs() < RESOLUTION_SCALE_TOLERANCE
    {
        return base.clone();
    }
    let center = (scale_x * scale_y).sqrt();
    let mut adjusted = base.clone();
    adjusted.reference_scale = center;
    adjusted.resolution_compensate = true;
    adjusted.multi_scale = true;
    if base.multi_scale {
        adjusted.min_scale = (base.min_scale * center).max(MIN_MATCH_SCALE);
        adjusted.max_scale = (adjusted.min_scale + 0.01)
            .max(base.max_scale * center)
            .min(MAX_MATCH_SCALE);
    } else {
        adjusted.min_scale = center.max(MIN_MATCH_SCALE);
        adjusted.max_scale = adjusted.min_scale;
    }
    adjusted
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatchHit {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub center_x: i32,
    pub center_y: i32,
    pub confidence: f64,
    pub scale: f64,
    pub found: bool,
}

impl Default for MatchHit {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            center_x: 0,
            center_y: 0,
            confidence: 0.0,
            scale: 1.0,
            found: false,
        }
    }
}

pub fn meets_threshold(confidence: f64, threshold: f64) -> bool {
    confidence + THRESHOLD_EPSILON >= threshold
}

pub fn scale_factors(options: &MatchOptions) -> Vec<f64> {
    if !options.multi_scale {
        return vec![1.0];
    }
    let min_scale = options.min_scale.min(options.max_scale);
    let max_scale = options.min_scale.max(options.max_scale);
    let mut scales = Vec::new();
    if max_scale - min_scale < SCALE_EPSILON {
        append_unique_scale(&mut scales, min_scale);
        return scales;
    }
    let ratio = max_scale / min_scale;
    let steps = if ratio <= 1.08 {
        3
    } else if ratio <= 1.2 {
        5
    } else if ratio <= 1.5 {
        7
    } else if ratio <= 2.0 {
        9
    } else {
        13
    };
    let log_min = min_scale.ln();
    let log_max = max_scale.ln();
    for step in 0..steps {
        let t = if steps > 1 {
            f64::from(step) / f64::from(steps - 1)
        } else {
            0.0
        };
        append_unique_scale(&mut scales, (log_min + t * (log_max - log_min)).exp());
    }
    scales.sort_by(f64::total_cmp);
    scales
}

fn append_unique_scale(scales: &mut Vec<f64>, scale: f64) {
    if scales
        .iter()
        .any(|existing| (existing - scale).abs() < SCALE_EPSILON)
    {
        return;
    }
    scales.push(scale);
}

pub fn find_peak(
    haystack: &GrayImage,
    needle: &GrayImage,
    options: &MatchOptions,
) -> Result<MatchHit, VisionError> {
    if haystack.pixels.is_empty() || needle.pixels.is_empty() {
        return Ok(MatchHit::default());
    }
    let hay = owned_gray(haystack)?;
    let factors = scale_factors(options);
    let needles = scaled_needles(needle, &factors)?;
    find_peak_across_scales(&hay, &factors, &needles, options)
}

pub fn find_all(
    haystack: &GrayImage,
    needle: &GrayImage,
    options: &MatchOptions,
) -> Result<Vec<MatchHit>, VisionError> {
    if haystack.pixels.is_empty() || needle.pixels.is_empty() {
        return Ok(Vec::new());
    }
    let hay = owned_gray(haystack)?;
    let factors = scale_factors(options);
    let needles = scaled_needles(needle, &factors)?;
    let mut matches = Vec::new();
    for (scale, needle_mat) in factors.iter().zip(needles.iter()) {
        matches.extend(collect_at_scale(
            &hay,
            needle_mat,
            *scale,
            options.threshold,
            true,
        )?);
    }
    let mut matches = dedupe_overlapping_top_left_first(matches);
    let hay_size = (hay.cols(), hay.rows());
    matches.retain(|hit| {
        meets_threshold(hit.confidence, options.threshold) && within_bounds(hit, hay_size)
    });
    matches.sort_by(top_left_before);
    Ok(matches)
}

pub fn dedupe_overlapping_top_left_first(mut matches: Vec<MatchHit>) -> Vec<MatchHit> {
    matches.sort_by(top_left_before);
    let mut kept = Vec::with_capacity(matches.len());
    for candidate in matches {
        let overlaps = kept
            .iter()
            .any(|existing| rectangles_overlap(existing, &candidate));
        if !overlaps {
            kept.push(candidate);
        }
    }
    kept
}

fn find_peak_across_scales(
    hay: &Mat,
    factors: &[f64],
    needles: &[Mat],
    options: &MatchOptions,
) -> Result<MatchHit, VisionError> {
    let mut best = MatchHit::default();
    if hay.empty() || factors.is_empty() || factors.len() != needles.len() {
        return Ok(best);
    }
    let consider = |index: usize, best: &mut MatchHit| -> Result<(), VisionError> {
        let candidate = find_peak_at_scale(hay, &needles[index], factors[index])?;
        if candidate.found && candidate.confidence > best.confidence {
            *best = candidate;
        }
        Ok(())
    };
    if options.resolution_compensate && factors.len() > 1 {
        let center = nearest_scale_index(factors, options.reference_scale);
        consider(center, &mut best)?;
        if meets_threshold(best.confidence, options.threshold) {
            return Ok(best);
        }
        for index in 0..factors.len() {
            if index != center {
                consider(index, &mut best)?;
            }
        }
        return Ok(best);
    }
    for index in 0..factors.len() {
        consider(index, &mut best)?;
    }
    Ok(best)
}

fn nearest_scale_index(factors: &[f64], target: f64) -> usize {
    factors
        .iter()
        .enumerate()
        .min_by(|(_, left), (_, right)| (*left - target).abs().total_cmp(&(*right - target).abs()))
        .map(|(index, _)| index)
        .unwrap_or(0)
}

fn find_peak_at_scale(hay: &Mat, needle: &Mat, scale: f64) -> Result<MatchHit, VisionError> {
    let hay_pixels = i64::from(hay.rows()) * i64::from(hay.cols());
    let needle_pixels = i64::from(needle.rows()) * i64::from(needle.cols());
    if hay_pixels <= COARSE_HAYSTACK_PIXELS
        || needle_pixels > COARSE_NEEDLE_PIXELS
        || hay.cols() < 4
        || hay.rows() < 4
        || needle.cols() < 2
        || needle.rows() < 2
    {
        return find_peak_direct(hay, needle, scale);
    }

    let mut hay_small = Mat::default();
    let mut needle_small = Mat::default();
    imgproc::resize(
        hay,
        &mut hay_small,
        Size::new((hay.cols() / 2).max(1), (hay.rows() / 2).max(1)),
        0.0,
        0.0,
        INTER_AREA,
    )
    .map_err(VisionError::OpenCv)?;
    imgproc::resize(
        needle,
        &mut needle_small,
        Size::new((needle.cols() / 2).max(1), (needle.rows() / 2).max(1)),
        0.0,
        0.0,
        INTER_AREA,
    )
    .map_err(VisionError::OpenCv)?;
    if !fits(
        needle_small.cols(),
        needle_small.rows(),
        hay_small.cols(),
        hay_small.rows(),
    ) {
        return find_peak_direct(hay, needle, scale);
    }
    let coarse = find_peak_direct(&hay_small, &needle_small, scale)?;
    if !coarse.found || coarse.confidence < COARSE_MIN_CONFIDENCE {
        return find_peak_direct(hay, needle, scale);
    }
    let margin_x = 8.max(needle.cols());
    let margin_y = 8.max(needle.rows());
    let mut rx = coarse.x * 2 - margin_x;
    let mut ry = coarse.y * 2 - margin_y;
    let mut rw = needle.cols() + margin_x * 2;
    let mut rh = needle.rows() + margin_y * 2;
    rx = rx.max(0);
    ry = ry.max(0);
    rw = rw.min(hay.cols() - rx);
    rh = rh.min(hay.rows() - ry);
    if rw < needle.cols() || rh < needle.rows() {
        return find_peak_direct(hay, needle, scale);
    }
    let roi = Mat::roi(hay, Rect::new(rx, ry, rw, rh)).map_err(VisionError::OpenCv)?;
    let roi = roi.try_clone().map_err(VisionError::OpenCv)?;
    let mut fine = find_peak_direct(&roi, needle, scale)?;
    if !fine.found {
        return find_peak_direct(hay, needle, scale);
    }
    fine.x += rx;
    fine.y += ry;
    fine.center_x = fine.x + fine.width / 2;
    fine.center_y = fine.y + fine.height / 2;
    Ok(fine)
}

fn find_peak_direct(hay: &Mat, needle: &Mat, scale: f64) -> Result<MatchHit, VisionError> {
    if !fits(needle.cols(), needle.rows(), hay.cols(), hay.rows()) {
        return Ok(MatchHit::default());
    }
    let mut correlation = Mat::default();
    imgproc::match_template(hay, needle, &mut correlation, TM_CCOEFF_NORMED, &no_array())
        .map_err(VisionError::OpenCv)?;
    let mut max_value = 0.0;
    let mut max_at = Point::default();
    imgproc_minmax(&correlation, &mut max_value, &mut max_at)?;
    Ok(make_hit(
        max_at,
        max_value,
        scale,
        needle.cols(),
        needle.rows(),
        hay.cols(),
        hay.rows(),
    ))
}

fn collect_at_scale(
    hay: &Mat,
    needle: &Mat,
    scale: f64,
    threshold: f64,
    enumerate_all: bool,
) -> Result<Vec<MatchHit>, VisionError> {
    if !fits(needle.cols(), needle.rows(), hay.cols(), hay.rows()) {
        return Ok(Vec::new());
    }
    let mut correlation = Mat::default();
    imgproc::match_template(hay, needle, &mut correlation, TM_CCOEFF_NORMED, &no_array())
        .map_err(VisionError::OpenCv)?;
    let mut max_value = 0.0;
    let mut max_at = Point::default();
    if !enumerate_all {
        imgproc_minmax(&correlation, &mut max_value, &mut max_at)?;
        if meets_threshold(max_value, threshold) {
            let hit = make_hit(
                max_at,
                max_value,
                scale,
                needle.cols(),
                needle.rows(),
                hay.cols(),
                hay.rows(),
            );
            if hit.found {
                return Ok(vec![hit]);
            }
        }
        return Ok(Vec::new());
    }

    let mut matches = Vec::new();
    let mut suppressed = correlation.try_clone().map_err(VisionError::OpenCv)?;
    loop {
        imgproc_minmax(&suppressed, &mut max_value, &mut max_at)?;
        if !meets_threshold(max_value, threshold) {
            break;
        }
        let hit = make_hit(
            max_at,
            max_value,
            scale,
            needle.cols(),
            needle.rows(),
            hay.cols(),
            hay.rows(),
        );
        if hit.found {
            matches.push(hit);
        }
        imgproc::rectangle(
            &mut suppressed,
            Rect::new(max_at.x, max_at.y, needle.cols(), needle.rows()),
            Scalar::from(-1.0),
            FILLED,
            8,
            0,
        )
        .map_err(VisionError::OpenCv)?;
    }
    Ok(matches)
}

fn imgproc_minmax(
    source: &Mat,
    max_value: &mut f64,
    max_at: &mut Point,
) -> Result<(), VisionError> {
    let mut min_value = 0.0;
    let mut min_at = Point::default();
    opencv::core::min_max_loc(
        source,
        Some(&mut min_value),
        Some(max_value),
        Some(&mut min_at),
        Some(max_at),
        &no_array(),
    )
    .map_err(VisionError::OpenCv)
}

fn scaled_needles(needle: &GrayImage, factors: &[f64]) -> Result<Vec<Mat>, VisionError> {
    let original = owned_gray(needle)?;
    let mut scaled = Vec::with_capacity(factors.len());
    for scale in factors {
        if (*scale - 1.0).abs() < SCALE_EPSILON {
            scaled.push(original.try_clone().map_err(VisionError::OpenCv)?);
            continue;
        }
        let width = (f64::from(original.cols()) * scale).round().max(1.0) as i32;
        let height = (f64::from(original.rows()) * scale).round().max(1.0) as i32;
        let mut resized = Mat::default();
        let interpolation = if *scale < 1.0 {
            INTER_AREA
        } else {
            INTER_LINEAR
        };
        imgproc::resize(
            &original,
            &mut resized,
            Size::new(width, height),
            0.0,
            0.0,
            interpolation,
        )
        .map_err(VisionError::OpenCv)?;
        scaled.push(resized);
    }
    Ok(scaled)
}

/// Resize with the same interpolation the matcher uses for a template scale.
pub fn resized_gray(image: &GrayImage, scale: f64) -> Result<GrayImage, VisionError> {
    let scaled = scaled_needles(image, &[scale])?;
    let mat = &scaled[0];
    let bytes = mat.data_bytes().map_err(VisionError::OpenCv)?;
    GrayImage::new(mat.cols(), mat.rows(), bytes.to_vec())
}

fn owned_gray(image: &GrayImage) -> Result<Mat, VisionError> {
    let view = Mat::new_rows_cols_with_data(image.height, image.width, &image.pixels)
        .map_err(VisionError::OpenCv)?;
    view.try_clone().map_err(VisionError::OpenCv)
}

/// OpenCV `kGrayscaleMaxMeanChannelSpread`.
pub const GRAYSCALE_MAX_MEAN_CHANNEL_SPREAD: f64 = 10.0;

/// Interleaved OpenCV B, G, R bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BgrImage {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

impl BgrImage {
    pub fn new(width: i32, height: i32, pixels: Vec<u8>) -> Result<Self, VisionError> {
        if width < 0 || height < 0 || pixels.len() != (width as usize) * (height as usize) * 3 {
            return Err(VisionError::BadImage);
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn filled(width: i32, height: i32, b: u8, g: u8, r: u8) -> Result<Self, VisionError> {
        let mut pixels = Vec::new();
        pixels.resize((width as usize) * (height as usize) * 3, 0);
        for pixel in pixels.chunks_exact_mut(3) {
            pixel[0] = b;
            pixel[1] = g;
            pixel[2] = r;
        }
        Self::new(width, height, pixels)
    }

    pub fn paste(&mut self, source: &BgrImage, x: i32, y: i32) {
        for row in 0..source.height {
            let target_y = y + row;
            if target_y < 0 || target_y >= self.height {
                continue;
            }
            for col in 0..source.width {
                let target_x = x + col;
                if target_x < 0 || target_x >= self.width {
                    continue;
                }
                let from = ((row * source.width + col) * 3) as usize;
                let to = ((target_y * self.width + target_x) * 3) as usize;
                self.pixels[to..to + 3].copy_from_slice(&source.pixels[from..from + 3]);
            }
        }
    }
}

/// Mean of the per-pixel maximum pairwise channel gap. Empty is `0`.
pub fn mean_channel_spread(image: &BgrImage) -> f64 {
    let mut sum = 0.0;
    let mut count = 0.0;
    for pixel in image.pixels.chunks_exact(3) {
        let b = i32::from(pixel[0]);
        let g = i32::from(pixel[1]);
        let r = i32::from(pixel[2]);
        sum += f64::from((b - g).abs().max((b - r).abs()).max((g - r).abs()));
        count += 1.0;
    }
    if count == 0.0 {
        0.0
    } else {
        sum / count
    }
}

pub fn is_effectively_grayscale(image: &BgrImage) -> bool {
    image.pixels.is_empty() || mean_channel_spread(image) <= GRAYSCALE_MAX_MEAN_CHANNEL_SPREAD
}

/// `isMatchRegionGrayscale`: an out-of-bounds box is not grayscale.
pub fn region_is_grayscale(image: &BgrImage, hit: &MatchHit) -> bool {
    if !within_bounds(hit, (image.width, image.height)) || hit.width <= 0 || hit.height <= 0 {
        return false;
    }
    let mut pixels = Vec::with_capacity((hit.width * hit.height * 3) as usize);
    for y in hit.y..hit.y + hit.height {
        let start = ((y * image.width + hit.x) * 3) as usize;
        let end = start + (hit.width as usize) * 3;
        pixels.extend_from_slice(&image.pixels[start..end]);
    }
    let crop = BgrImage {
        width: hit.width,
        height: hit.height,
        pixels,
    };
    is_effectively_grayscale(&crop)
}

pub fn to_gray(image: &BgrImage) -> Result<GrayImage, VisionError> {
    if image.width == 0 || image.height == 0 {
        return GrayImage::new(image.width, image.height, Vec::new());
    }
    let source = owned_bgr(image)?;
    let mut gray = Mat::default();
    imgproc::cvt_color(&source, &mut gray, imgproc::COLOR_BGR2GRAY, 0)
        .map_err(VisionError::OpenCv)?;
    let bytes = gray.data_bytes().map_err(VisionError::OpenCv)?;
    GrayImage::new(gray.cols(), gray.rows(), bytes.to_vec())
}

pub fn find_peak_bgr(
    haystack: &BgrImage,
    needle: &BgrImage,
    options: &MatchOptions,
) -> Result<MatchHit, VisionError> {
    if haystack.pixels.is_empty() || needle.pixels.is_empty() {
        return Ok(MatchHit::default());
    }
    let haystack = owned_bgr(haystack)?;
    let factors = scale_factors(options);
    let needles = scaled_bgr(needle, &factors)?;
    find_peak_across_scales(&haystack, &factors, &needles, options)
}

pub fn find_all_bgr(
    haystack: &BgrImage,
    needle: &BgrImage,
    options: &MatchOptions,
) -> Result<Vec<MatchHit>, VisionError> {
    if haystack.pixels.is_empty() || needle.pixels.is_empty() {
        return Ok(Vec::new());
    }
    let haystack = owned_bgr(haystack)?;
    let factors = scale_factors(options);
    let needles = scaled_bgr(needle, &factors)?;
    let mut matches = Vec::new();
    for (scale, needle_mat) in factors.iter().zip(needles.iter()) {
        matches.extend(collect_at_scale(
            &haystack,
            needle_mat,
            *scale,
            options.threshold,
            true,
        )?);
    }
    let mut matches = dedupe_overlapping_top_left_first(matches);
    let hay_size = (haystack.cols(), haystack.rows());
    matches.retain(|hit| {
        meets_threshold(hit.confidence, options.threshold) && within_bounds(hit, hay_size)
    });
    matches.sort_by(top_left_before);
    Ok(matches)
}

fn scaled_bgr(needle: &BgrImage, factors: &[f64]) -> Result<Vec<Mat>, VisionError> {
    let original = owned_bgr(needle)?;
    let mut scaled = Vec::with_capacity(factors.len());
    for scale in factors {
        if (*scale - 1.0).abs() < SCALE_EPSILON {
            scaled.push(original.try_clone().map_err(VisionError::OpenCv)?);
            continue;
        }
        let width = (f64::from(original.cols()) * scale).round().max(1.0) as i32;
        let height = (f64::from(original.rows()) * scale).round().max(1.0) as i32;
        let mut resized = Mat::default();
        let interpolation = if *scale < 1.0 {
            INTER_AREA
        } else {
            INTER_LINEAR
        };
        imgproc::resize(
            &original,
            &mut resized,
            Size::new(width, height),
            0.0,
            0.0,
            interpolation,
        )
        .map_err(VisionError::OpenCv)?;
        scaled.push(resized);
    }
    Ok(scaled)
}

fn owned_bgr(image: &BgrImage) -> Result<Mat, VisionError> {
    let pixels: Vec<opencv::core::Vec3b> = image
        .pixels
        .chunks_exact(3)
        .map(|pixel| opencv::core::Vec3b::from([pixel[0], pixel[1], pixel[2]]))
        .collect();
    let view = Mat::new_rows_cols_with_data(image.height, image.width, &pixels)
        .map_err(VisionError::OpenCv)?;
    view.try_clone().map_err(VisionError::OpenCv)
}

fn fits(needle_width: i32, needle_height: i32, hay_width: i32, hay_height: i32) -> bool {
    needle_width > 0
        && needle_height > 0
        && needle_width <= hay_width
        && needle_height <= hay_height
}

fn within_bounds(hit: &MatchHit, hay: (i32, i32)) -> bool {
    hit.x >= 0 && hit.y >= 0 && hit.x + hit.width <= hay.0 && hit.y + hit.height <= hay.1
}

fn make_hit(
    location: Point,
    confidence: f64,
    scale: f64,
    needle_width: i32,
    needle_height: i32,
    hay_width: i32,
    hay_height: i32,
) -> MatchHit {
    let hit = MatchHit {
        x: location.x,
        y: location.y,
        width: needle_width,
        height: needle_height,
        center_x: location.x + needle_width / 2,
        center_y: location.y + needle_height / 2,
        confidence,
        scale,
        found: false,
    };
    MatchHit {
        found: within_bounds(&hit, (hay_width, hay_height)),
        ..hit
    }
}

fn rectangles_overlap(left: &MatchHit, right: &MatchHit) -> bool {
    let x1 = left.x.max(right.x);
    let y1 = left.y.max(right.y);
    let x2 = (left.x + left.width).min(right.x + right.width);
    let y2 = (left.y + left.height).min(right.y + right.height);
    (x2 - x1) > 0 && (y2 - y1) > 0
}

fn top_left_before(left: &MatchHit, right: &MatchHit) -> std::cmp::Ordering {
    left.y.cmp(&right.y).then(left.x.cmp(&right.x))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_needle() -> GrayImage {
        let mut needle = GrayImage::filled(8, 6, 200).unwrap();
        needle.pixels[1 * 8 + 1] = 10;
        needle.pixels[4 * 8 + 6] = 255;
        needle
    }

    fn two_copies() -> (GrayImage, GrayImage) {
        let needle = sample_needle();
        let mut hay = GrayImage::filled(40, 30, 40).unwrap();
        hay.paste(&needle, 10, 12);
        hay.paste(&needle, 22, 3);
        (hay, needle)
    }

    #[test]
    fn threshold_uses_a_ten_thousandth_of_slack() {
        assert!(meets_threshold(0.8499, 0.85));
        assert!(!meets_threshold(0.8498, 0.85));
    }

    #[test]
    fn default_search_uses_one_scale_and_a_narrow_band_uses_seven() {
        assert_eq!(scale_factors(&MatchOptions::default()), vec![1.0]);
        let mut options = MatchOptions::default();
        options.multi_scale = true;
        let scales = scale_factors(&options);
        assert_eq!(scales.len(), 7);
        assert!((scales[0] - 0.9).abs() < 1e-12);
        assert!((scales[3] - 0.994_987_437_106_62).abs() < 1e-12);
        assert!((scales[6] - 1.1).abs() < 1e-12);
    }

    #[test]
    fn identical_copies_peak_at_the_upper_copy() {
        let (hay, needle) = two_copies();
        let peak = find_peak(&hay, &needle, &MatchOptions::default()).unwrap();
        assert!(peak.found);
        assert_eq!((peak.x, peak.y), (22, 3));
        assert!((peak.confidence - 1.0).abs() < 1e-6);
        assert_eq!((peak.center_x, peak.center_y), (26, 6));
    }

    #[test]
    fn all_hits_are_top_left_first_and_drop_the_partial_overlap() {
        let (hay, needle) = two_copies();
        let hits = find_all(&hay, &needle, &MatchOptions::default()).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!((hits[0].x, hits[0].y), (22, 3));
        assert_eq!((hits[1].x, hits[1].y), (10, 12));
        let mut loose = MatchOptions::default();
        // A lower threshold reports a box above each exact copy. Top-left
        // dedupe then keeps that box and drops the perfect overlap.
        loose.threshold = 0.2;
        let loose_hits = find_all(&hay, &needle, &loose).unwrap();
        assert_eq!(loose_hits.len(), 2);
        assert_eq!((loose_hits[0].x, loose_hits[0].y), (22, 1));
        assert_eq!((loose_hits[1].x, loose_hits[1].y), (10, 10));
        assert!((loose_hits[0].confidence - 0.214_512_587).abs() < 1e-5);
    }

    #[test]
    fn a_flat_image_scores_one_and_a_miss_stays_out_of_the_list() {
        let hay = GrayImage::filled(12, 12, 7).unwrap();
        let needle = GrayImage::filled(4, 4, 7).unwrap();
        let peak = find_peak(&hay, &needle, &MatchOptions::default()).unwrap();
        assert!(peak.found);
        assert!((peak.confidence - 1.0).abs() < 1e-6);
        let mut different = GrayImage::filled(4, 4, 200).unwrap();
        different.pixels[0] = 1;
        different.pixels[5] = 40;
        different.pixels[10] = 90;
        different.pixels[15] = 255;
        let miss = find_peak(&hay, &different, &MatchOptions::default()).unwrap();
        assert!(miss.confidence < 0.85 || !miss.found);
        assert!(find_all(&hay, &different, &MatchOptions::default())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn overlapping_boxes_keep_the_upper_left_one() {
        let upper = MatchHit {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
            confidence: 0.9,
            found: true,
            ..MatchHit::default()
        };
        let lower = MatchHit {
            x: 6,
            y: 4,
            width: 10,
            height: 10,
            confidence: 0.99,
            found: true,
            ..MatchHit::default()
        };
        let kept = dedupe_overlapping_top_left_first(vec![lower, upper]);
        assert_eq!(kept.len(), 1);
        assert_eq!((kept[0].x, kept[0].y), (0, 0));
    }

    #[test]
    fn a_large_frame_still_finds_the_pasted_template() {
        let mut needle = GrayImage::filled(64, 64, 180).unwrap();
        for row in 0..64 {
            for col in 0..64 {
                needle.pixels[(row * 64 + col) as usize] = ((row * 3 + col * 5) % 251) as u8;
            }
        }
        let mut hay = GrayImage::filled(1000, 1000, 20).unwrap();
        hay.paste(&needle, 640, 480);
        let peak = find_peak(&hay, &needle, &MatchOptions::default()).unwrap();
        assert_eq!((peak.x, peak.y), (640, 480));
        assert!((peak.confidence - 1.0).abs() < 1e-5);
    }

    fn color_pattern() -> (BgrImage, BgrImage) {
        let mut pixels = vec![0u8; 8 * 6 * 3];
        for row in 0..6 {
            for col in 0..8 {
                let tone = ((row * 3 + col * 5) % 180) as u8;
                let at = ((row * 8 + col) * 3) as usize;
                pixels[at] = tone;
                pixels[at + 1] = 255 - tone;
                pixels[at + 2] = tone / 2 + 40;
            }
        }
        let needle = BgrImage::new(8, 6, pixels).unwrap();
        let mut hay = BgrImage::filled(40, 30, 30, 30, 30).unwrap();
        hay.paste(&needle, 10, 4);
        (needle, hay)
    }

    #[test]
    fn equal_channels_are_grayscale_and_a_color_gap_is_not() {
        let gray = BgrImage::filled(4, 4, 40, 40, 40).unwrap();
        assert_eq!(mean_channel_spread(&gray), 0.0);
        assert!(is_effectively_grayscale(&gray));
        let mut color = gray.clone();
        color.pixels[0] = 0;
        color.pixels[1] = 0;
        color.pixels[2] = 255;
        assert!(mean_channel_spread(&color) > GRAYSCALE_MAX_MEAN_CHANNEL_SPREAD);
        assert!(!is_effectively_grayscale(&color));
    }

    #[test]
    fn a_color_template_matches_its_color_copy() {
        let (needle, hay) = color_pattern();
        let peak = find_peak_bgr(&hay, &needle, &MatchOptions::default()).unwrap();
        assert_eq!((peak.x, peak.y), (10, 4));
        assert!((peak.confidence - 1.0).abs() < 1e-5);
        assert!(!region_is_grayscale(&hay, &peak));
        let gray = to_gray(&hay).unwrap();
        let mut desaturated = BgrImage::filled(hay.width, hay.height, 0, 0, 0).unwrap();
        for (index, tone) in gray.pixels.iter().enumerate() {
            let at = index * 3;
            desaturated.pixels[at..at + 3].fill(*tone);
        }
        assert!(region_is_grayscale(
            &desaturated,
            &MatchHit {
                x: 10,
                y: 4,
                width: 8,
                height: 6,
                found: true,
                ..MatchHit::default()
            }
        ));
    }

    #[test]
    fn capture_scale_uses_one_geometric_mean_unless_the_block_already_sweeps() {
        let base = MatchOptions::default();
        let same = match_options_for_capture(&base, 40, 30, 40, 30);
        assert!(!same.resolution_compensate);
        assert!((same.reference_scale - 1.0).abs() < 1e-12);

        let near = match_options_for_capture(&base, 1000, 1000, 1004, 1004);
        assert!(!near.resolution_compensate);

        let wide = match_options_for_capture(&base, 10, 30, 80, 30);
        assert!(!wide.resolution_compensate);
        assert!((wide.min_scale - base.min_scale).abs() < 1e-12);

        let doubled = match_options_for_capture(&base, 40, 30, 80, 60);
        assert!(doubled.resolution_compensate);
        assert!(doubled.multi_scale);
        assert!((doubled.reference_scale - 2.0).abs() < 1e-12);
        assert!((doubled.min_scale - 2.0).abs() < 1e-12);
        assert!((doubled.max_scale - 2.0).abs() < 1e-12);

        let mut sweeping = base.clone();
        sweeping.multi_scale = true;
        sweeping.min_scale = 0.9;
        sweeping.max_scale = 1.1;
        let band = match_options_for_capture(&sweeping, 40, 30, 80, 60);
        assert!((band.min_scale - 1.8).abs() < 1e-12);
        assert!((band.max_scale - 2.2).abs() < 1e-12);
        assert!((band.reference_scale - 2.0).abs() < 1e-12);
    }

    #[test]
    fn a_doubled_window_matches_the_enlarged_copy_only_at_the_capture_scale() {
        let needle = sample_needle();
        let enlarged = resized_gray(&needle, 2.0).unwrap();
        let mut hay = GrayImage::filled(40, 30, 40).unwrap();
        hay.paste(&enlarged, 4, 4);
        let plain = find_peak(&hay, &needle, &MatchOptions::default()).unwrap();
        assert!(plain.confidence < 0.85, "{}", plain.confidence);
        let scaled = match_options_for_capture(&MatchOptions::default(), 40, 30, 80, 60);
        let hit = find_peak(&hay, &needle, &scaled).unwrap();
        assert!(hit.found, "{}", hit.confidence);
        assert!((hit.scale - 2.0).abs() < 1e-9);
        assert!((hit.confidence - 1.0).abs() < 1e-4);
    }
}
