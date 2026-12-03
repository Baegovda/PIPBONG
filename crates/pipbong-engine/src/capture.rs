//! Capture fallback order from `ScreenCapture::captureSearchAreaForImageFind`.
//!
//! The host supplies each attempt. This module only chooses which attempt is searched.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFindCaptureMode {
    Hybrid = 0,
    ClientOnly = 1,
}

#[derive(Debug, Clone)]
pub struct TargetWindowCapture<T> {
    pub has_window: bool,
    pub run_without_target: bool,
    pub mode: ImageFindCaptureMode,
    pub full_screen: Option<T>,
    pub screen_bitblt: Option<T>,
    pub full_screen_crop: Option<T>,
    pub window: Option<T>,
}

#[derive(Debug, Clone)]
pub struct PhysicalRectCapture<T> {
    pub dxgi: Option<T>,
    pub bitblt: Option<T>,
    pub region: Option<T>,
}

#[derive(Debug, Clone)]
pub enum ImageFindCaptureSet<T> {
    TargetWindow(TargetWindowCapture<T>),
    PhysicalRect(PhysicalRectCapture<T>),
}

pub fn select_image_find_capture<T: Clone>(
    set: &ImageFindCaptureSet<T>,
    mostly_black: impl Fn(&T) -> bool,
) -> Option<T> {
    match set {
        ImageFindCaptureSet::TargetWindow(frames) => select_target_window(frames, &mostly_black),
        ImageFindCaptureSet::PhysicalRect(frames) => select_physical_rect(frames, &mostly_black),
    }
}

fn acceptable<T>(frame: &Option<T>, mostly_black: &impl Fn(&T) -> bool) -> bool {
    frame.as_ref().is_some_and(|image| !mostly_black(image))
}

fn select_target_window<T: Clone>(
    frames: &TargetWindowCapture<T>,
    mostly_black: &impl Fn(&T) -> bool,
) -> Option<T> {
    if !frames.has_window {
        if frames.run_without_target {
            return frames.full_screen.clone();
        }
        return None;
    }
    match frames.mode {
        ImageFindCaptureMode::ClientOnly => frames.window.clone(),
        ImageFindCaptureMode::Hybrid => {
            if acceptable(&frames.screen_bitblt, mostly_black) {
                return frames.screen_bitblt.clone();
            }
            if acceptable(&frames.full_screen_crop, mostly_black) {
                return frames.full_screen_crop.clone();
            }
            frames.window.clone()
        }
    }
}

fn select_physical_rect<T: Clone>(
    frames: &PhysicalRectCapture<T>,
    mostly_black: &impl Fn(&T) -> bool,
) -> Option<T> {
    let physical = select_screen_rect(frames, mostly_black);
    if acceptable(&physical, mostly_black) {
        return physical;
    }
    frames.region.clone()
}

fn select_screen_rect<T: Clone>(
    frames: &PhysicalRectCapture<T>,
    mostly_black: &impl Fn(&T) -> bool,
) -> Option<T> {
    if acceptable(&frames.dxgi, mostly_black) {
        return frames.dxgi.clone();
    }
    if !acceptable(&frames.bitblt, mostly_black) && acceptable(&frames.region, mostly_black) {
        return frames.region.clone();
    }
    frames.bitblt.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipbong_vision::GrayImage;

    fn bright() -> GrayImage {
        GrayImage::filled(8, 8, 40).expect("bright")
    }

    fn dark(value: u8) -> GrayImage {
        GrayImage::filled(8, 8, value).expect("dark")
    }

    fn black(image: &GrayImage) -> bool {
        image.pixels.iter().all(|pixel| *pixel < 8)
    }

    fn target(mode: ImageFindCaptureMode) -> TargetWindowCapture<GrayImage> {
        TargetWindowCapture {
            has_window: true,
            run_without_target: false,
            mode,
            full_screen: None,
            screen_bitblt: None,
            full_screen_crop: None,
            window: None,
        }
    }

    #[test]
    fn hybrid_prefers_a_usable_screen_copy_then_the_crop() {
        let mut frames = target(ImageFindCaptureMode::Hybrid);
        frames.screen_bitblt = Some(bright());
        frames.full_screen_crop = Some(dark(200));
        frames.window = Some(dark(0));
        let chosen = select_target_window(&frames, &black).expect("screen copy");
        assert_eq!(chosen.pixels[0], 40);

        frames.screen_bitblt = Some(dark(0));
        let chosen = select_target_window(&frames, &black).expect("crop");
        assert_eq!(chosen.pixels[0], 200);

        frames.full_screen_crop = Some(dark(1));
        let chosen = select_target_window(&frames, &black).expect("window");
        assert_eq!(chosen.pixels[0], 0);
    }

    #[test]
    fn client_only_keeps_the_window_copy() {
        let mut frames = target(ImageFindCaptureMode::ClientOnly);
        frames.screen_bitblt = Some(bright());
        frames.window = Some(dark(0));
        let chosen = select_target_window(&frames, &black).expect("window");
        assert_eq!(chosen.pixels[0], 0);
    }

    #[test]
    fn no_window_searches_only_when_a_target_is_optional() {
        let mut frames = target(ImageFindCaptureMode::Hybrid);
        frames.has_window = false;
        frames.full_screen = Some(bright());
        assert!(select_target_window(&frames, &black).is_none());
        frames.run_without_target = true;
        assert_eq!(
            select_target_window(&frames, &black)
                .expect("full screen")
                .pixels[0],
            40
        );
    }

    #[test]
    fn a_black_physical_rectangle_is_replaced_by_the_region_fallback() {
        let frames = PhysicalRectCapture {
            dxgi: Some(dark(0)),
            bitblt: Some(dark(1)),
            region: Some(dark(2)),
        };
        let chosen = select_physical_rect(&frames, &black).expect("region");
        assert_eq!(chosen.pixels[0], 2);

        let frames = PhysicalRectCapture {
            dxgi: Some(bright()),
            bitblt: Some(dark(1)),
            region: Some(dark(2)),
        };
        assert_eq!(
            select_physical_rect(&frames, &black).expect("dxgi").pixels[0],
            40
        );

        let frames = PhysicalRectCapture {
            dxgi: None,
            bitblt: Some(dark(1)),
            region: None,
        };
        assert!(select_physical_rect(&frames, &black).is_none());
    }
}
