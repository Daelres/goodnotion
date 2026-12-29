use crate::{PdfError, RenderedPage};
use goodnotion_core::hash_bytes;
use objc2_core_foundation::{CFData, CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGDataProvider, CGImageAlphaInfo,
    CGImageByteOrderInfo, CGPDFBox, CGPDFDocument, CGPDFPage,
};
use std::path::Path;

const MAX_RENDER_DIMENSION_PX: usize = 10_000;

pub fn render_pdf(pdf_path: &Path, dpi: u32) -> Result<Vec<RenderedPage>, PdfError> {
    if dpi == 0 {
        return Err(PdfError::RenderFailed {
            page: 0,
            reason: "DPI must be greater than zero".to_string(),
        });
    }

    let pdf_bytes = std::fs::read(pdf_path)?;
    let cf_data = CFData::from_bytes(&pdf_bytes);
    let provider = CGDataProvider::with_cf_data(Some(&cf_data))
        .ok_or_else(|| PdfError::OpenFailed("could not create CGDataProvider".to_string()))?;
    let document = CGPDFDocument::with_provider(Some(&provider)).ok_or_else(|| {
        PdfError::OpenFailed(format!("invalid or unreadable PDF: {}", pdf_path.display()))
    })?;

    let page_count = CGPDFDocument::number_of_pages(Some(&document));
    let scale = f64::from(dpi) / 72.0;
    let color_space = CGColorSpace::new_device_rgb().ok_or_else(|| PdfError::RenderFailed {
        page: 0,
        reason: "could not create RGB color space".to_string(),
    })?;

    let mut pages = Vec::with_capacity(page_count);
    for page_idx in 1..=page_count {
        let page = CGPDFDocument::page(Some(&document), page_idx).ok_or_else(|| {
            PdfError::RenderFailed {
                page: page_idx,
                reason: "missing PDF page".to_string(),
            }
        })?;

        let crop_rect: CGRect = CGPDFPage::box_rect(Some(&page), CGPDFBox::CropBox);
        let rotation = CGPDFPage::rotation_angle(Some(&page)).rem_euclid(360);
        let (point_width, point_height) = if rotation == 90 || rotation == 270 {
            (crop_rect.size.height, crop_rect.size.width)
        } else {
            (crop_rect.size.width, crop_rect.size.height)
        };

        let raw_width = (point_width * scale).ceil();
        let raw_height = (point_height * scale).ceil();
        if !raw_width.is_finite()
            || !raw_height.is_finite()
            || raw_width > MAX_RENDER_DIMENSION_PX as f64
            || raw_height > MAX_RENDER_DIMENSION_PX as f64
        {
            return Err(PdfError::RenderFailed {
                page: page_idx,
                reason: format!(
                    "rendered dimensions ({raw_width}x{raw_height} px) exceed {MAX_RENDER_DIMENSION_PX} px limit"
                ),
            });
        }

        let width = (raw_width as usize).max(1);
        let height = (raw_height as usize).max(1);
        let bytes_per_row = width * 4;
        let mut buffer = vec![255u8; bytes_per_row * height];

        let bitmap_info =
            CGImageByteOrderInfo::Order32Big.0 | CGImageAlphaInfo::PremultipliedLast.0;
        // SAFETY: `buffer` is valid for `bytes_per_row * height` bytes, outlives `ctx`,
        // and `color_space` is a valid retained CGColorSpace.
        let ctx: CFRetained<CGContext> = unsafe {
            CGBitmapContextCreate(
                buffer.as_mut_ptr().cast(),
                width,
                height,
                8,
                bytes_per_row,
                Some(&color_space),
                bitmap_info,
            )
        }
        .ok_or_else(|| PdfError::RenderFailed {
            page: page_idx,
            reason: "CGBitmapContextCreate returned null".to_string(),
        })?;

        CGContext::set_rgb_fill_color(Some(&ctx), 1.0, 1.0, 1.0, 1.0);
        CGContext::fill_rect(
            Some(&ctx),
            CGRect::new(
                CGPoint::new(0.0, 0.0),
                CGSize::new(width as f64, height as f64),
            ),
        );
        // Apply DPI scaling separately because CGPDFPageGetDrawingTransform does not upscale.
        CGContext::scale_ctm(Some(&ctx), scale, scale);
        let target_rect = CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(point_width, point_height),
        );
        let transform =
            CGPDFPage::drawing_transform(Some(&page), CGPDFBox::CropBox, target_rect, 0, true);
        CGContext::concat_ctm(Some(&ctx), transform);
        CGContext::clip_to_rect(Some(&ctx), crop_rect);
        CGContext::draw_pdf_page(Some(&ctx), Some(&page));

        drop(ctx);

        let blake3 = hash_bytes(&buffer);
        let png_bytes = encode_rgba_png(width as u32, height as u32, &buffer)?;

        pages.push(RenderedPage {
            page_number: page_idx,
            png_bytes,
            blake3,
        });
    }

    Ok(pages)
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, PdfError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| PdfError::PngEncode(e.to_string()))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| PdfError::PngEncode(e.to_string()))?;
    }
    Ok(out)
}
