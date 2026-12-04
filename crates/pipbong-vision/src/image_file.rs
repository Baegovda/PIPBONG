use opencv::core::{Mat, MatTraitConst, Scalar, Vec3b, CV_8UC3};
use opencv::imgcodecs::{self, IMREAD_COLOR};

use crate::matcher::VisionError;

/// Writes one solid BGR PNG. The channel order matches OpenCV `imwrite`.
pub fn write_solid_png(
    path: &std::path::Path,
    width: i32,
    height: i32,
    blue: u8,
    green: u8,
    red: u8,
) -> Result<(), VisionError> {
    if width < 1 || height < 1 {
        return Err(VisionError::BadImage);
    }
    let mat = Mat::new_rows_cols_with_default(
        height,
        width,
        CV_8UC3,
        Scalar::new(blue as f64, green as f64, red as f64, 0.0),
    )
    .map_err(VisionError::OpenCv)?;
    let text = path.to_str().ok_or(VisionError::BadImage)?;
    let wrote = imgcodecs::imwrite(text, &mat, &opencv::core::Vector::new())
        .map_err(VisionError::OpenCv)?;
    if wrote {
        Ok(())
    } else {
        Err(VisionError::BadImage)
    }
}

/// Reads the first pixel of a color image as BGR.
pub fn read_first_bgr(path: &std::path::Path) -> Result<(u8, u8, u8), VisionError> {
    let text = path.to_str().ok_or(VisionError::BadImage)?;
    let mat = imgcodecs::imread(text, IMREAD_COLOR).map_err(VisionError::OpenCv)?;
    if mat.empty() || mat.cols() < 1 || mat.rows() < 1 {
        return Err(VisionError::BadImage);
    }
    let pixel = mat.at_2d::<Vec3b>(0, 0).map_err(VisionError::OpenCv)?;
    Ok((pixel[0], pixel[1], pixel[2]))
}
