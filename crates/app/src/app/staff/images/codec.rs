//! 幕僚图片校验、缩放重编码与出站消息打包。
use std::{fs, io::Read, path::Path};

const IMAGE_LIMIT: u64 = 2 * 1024 * 1024;
const EDGE: u32 = 2048;

pub(in crate::app::staff) fn staff_can_send(
    busy: bool,
    uploading: bool,
    text: &str,
    images: usize,
) -> bool {
    !busy && !uploading && (!text.trim().is_empty() || images > 0)
}

pub(in crate::app::staff) fn staff_outgoing(
    text: &str,
    images: &[String],
) -> Result<(String, String), &'static str> {
    let visible = text.trim();
    if images.is_empty() {
        if visible.is_empty() {
            return Err("empty");
        }
        return Ok((visible.to_owned(), title_from(visible, images)));
    }
    if images.len() > norma::protocol::MAX_CHAT_IMAGES {
        return Err("too_many_images");
    }
    Ok((
        norma::protocol::compose_image_message(visible, images)?,
        title_from(visible, images),
    ))
}

fn title_from(visible: &str, images: &[String]) -> String {
    let named = images
        .first()
        .and_then(|path| Path::new(path).file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("image");
    let source = visible
        .lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .unwrap_or(named);
    source.chars().take(60).collect()
}

pub(in crate::app::staff) fn store_picked_image(
    database: &Path,
    workspace: &str,
    path: &Path,
) -> Result<String, &'static str> {
    let meta = fs::symlink_metadata(path).map_err(|_| "invalid_image")?;
    if !meta.file_type().is_file() || meta.len() == 0 || meta.len() > IMAGE_LIMIT {
        return Err("invalid_image");
    }
    let file = fs::File::open(path).map_err(|_| "invalid_image")?;
    let mut bytes = Vec::new();
    file.take(IMAGE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "invalid_image")?;
    if bytes.is_empty() || bytes.len() as u64 > IMAGE_LIMIT {
        return Err("invalid_image");
    }
    crate::mobile::accept_chat_image(database, workspace, &bytes)
}

/// 剪贴板同时有文件名和图片时收图片。纯文字返回 None，交给输入框。
pub(in crate::app::staff) fn staff_image_from_clipboard(
    system: Option<gpui::Image>,
    item: Option<&gpui::ClipboardItem>,
) -> Option<gpui::Image> {
    system.or_else(|| item.and_then(crate::app::clipboard_image::image_from_clipboard_item))
}

pub(in crate::app::staff) fn prepare_staff_clipboard_image(
    image: &gpui::Image,
) -> Result<Vec<u8>, &'static str> {
    if image.bytes().is_empty() {
        return Err("invalid_image");
    }
    let format = match image.format() {
        gpui::ImageFormat::Png => image::ImageFormat::Png,
        gpui::ImageFormat::Jpeg => image::ImageFormat::Jpeg,
        gpui::ImageFormat::Webp => image::ImageFormat::WebP,
        gpui::ImageFormat::Gif => image::ImageFormat::Gif,
        gpui::ImageFormat::Bmp => image::ImageFormat::Bmp,
        gpui::ImageFormat::Tiff => image::ImageFormat::Tiff,
        gpui::ImageFormat::Svg | gpui::ImageFormat::Ico | gpui::ImageFormat::Pnm => {
            return Err("invalid_image");
        }
    };
    let decoded =
        image::load_from_memory_with_format(image.bytes(), format).map_err(|_| "invalid_image")?;
    if decoded.width() == 0 || decoded.height() == 0 {
        return Err("invalid_image");
    }
    let fits = decoded.width() <= EDGE
        && decoded.height() <= EDGE
        && image.bytes().len() <= IMAGE_LIMIT as usize;
    if fits
        && matches!(
            image.format(),
            gpui::ImageFormat::Png | gpui::ImageFormat::Jpeg
        )
    {
        return Ok(image.bytes().to_vec());
    }
    encode_staff_image(&fit_staff_image(decoded))
}

fn fit_staff_image(image: image::DynamicImage) -> image::DynamicImage {
    let (width, height) = (image.width(), image.height());
    if width <= EDGE && height <= EDGE {
        return image;
    }
    let scale = (EDGE as f32 / width as f32).min(EDGE as f32 / height as f32);
    let fitted_width = ((width as f32) * scale).floor().max(1.0) as u32;
    let fitted_height = ((height as f32) * scale).floor().max(1.0) as u32;
    image.resize(
        fitted_width.min(EDGE),
        fitted_height.min(EDGE),
        image::imageops::FilterType::Triangle,
    )
}

fn encode_staff_image(image: &image::DynamicImage) -> Result<Vec<u8>, &'static str> {
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|_| "invalid_image")?;
    if png.len() <= IMAGE_LIMIT as usize {
        return Ok(png);
    }
    let rgb = image.to_rgb8();
    for quality in [85, 70, 50, 30] {
        let mut jpeg = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
            std::io::Cursor::new(&mut jpeg),
            quality,
        );
        if encoder.encode_image(&rgb).is_ok()
            && jpeg.len() <= IMAGE_LIMIT as usize
            && !jpeg.is_empty()
        {
            return Ok(jpeg);
        }
    }
    Err("invalid_image")
}
