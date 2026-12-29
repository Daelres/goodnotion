//! PDF page rendering to PNG images with BLAKE3 pixel hashes.

use std::path::Path;
use thiserror::Error;

#[cfg(target_os = "macos")]
mod macos;

/// Errors returned by PDF rendering.
#[derive(Debug, Error)]
pub enum PdfError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to open PDF document: {0}")]
    OpenFailed(String),
    #[error("failed to render PDF page {page}: {reason}")]
    RenderFailed { page: usize, reason: String },
    #[error("PNG encoding failed: {0}")]
    PngEncode(String),
    #[error("PDF rendering is not supported on this platform yet")]
    UnsupportedPlatform,
}

/// A single rendered PDF page.
#[derive(Debug, Clone)]
pub struct RenderedPage {
    pub page_number: usize,
    pub png_bytes: Vec<u8>,
    pub blake3: String,
}

/// Renders a PDF file into one PNG per page at the requested DPI.
pub trait PageRenderer {
    fn render_pdf(&self, pdf_path: &Path, dpi: u32) -> Result<Vec<RenderedPage>, PdfError>;
}

/// Default platform PDF renderer.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlatformPageRenderer;

impl PageRenderer for PlatformPageRenderer {
    fn render_pdf(&self, pdf_path: &Path, dpi: u32) -> Result<Vec<RenderedPage>, PdfError> {
        #[cfg(target_os = "macos")]
        {
            macos::render_pdf(pdf_path, dpi)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (pdf_path, dpi);
            Err(PdfError::UnsupportedPlatform)
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use super::{PageRenderer, PdfError, PlatformPageRenderer};

    #[cfg(target_os = "macos")]
    fn build_synthetic_pdf(page_texts: &[&str], rotate_deg: Option<i32>) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();

        // 1: Catalog, 2: Pages
        offsets.push(pdf.len());
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

        let first_page_id = 3;
        let font_id = first_page_id + page_texts.len() * 2;
        let kids: Vec<String> = (0..page_texts.len())
            .map(|i| format!("{} 0 R", first_page_id + i * 2))
            .collect();

        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
                kids.join(" "),
                page_texts.len()
            )
            .as_bytes(),
        );

        let rotate_entry = rotate_deg
            .map(|deg| format!(" /Rotate {deg}"))
            .unwrap_or_default();

        for (i, text) in page_texts.iter().enumerate() {
            let page_id = first_page_id + i * 2;
            let content_id = page_id + 1;
            let escaped = text
                .replace('\\', "\\\\")
                .replace('(', "\\(")
                .replace(')', "\\)");
            let stream = format!("BT /F1 24 Tf 72 720 Td ({escaped}) Tj ET\n");

            offsets.push(pdf.len());
            pdf.extend_from_slice(
                format!(
                    "{page_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792]{rotate_entry} /Resources << /Font << /F1 {font_id} 0 R >> >> /Contents {content_id} 0 R >>\nendobj\n"
                )
                .as_bytes(),
            );

            offsets.push(pdf.len());
            pdf.extend_from_slice(
                format!(
                    "{content_id} 0 obj\n<< /Length {} >>\nstream\n{stream}endstream\nendobj\n",
                    stream.len()
                )
                .as_bytes(),
            );
        }

        offsets.push(pdf.len());
        pdf.extend_from_slice(
            format!(
                "{font_id} 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n"
            )
            .as_bytes(),
        );

        let xref_offset = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len() + 1).as_bytes());
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
                offsets.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn renders_synthetic_two_page_pdf_on_macos() {
        let dir = std::env::temp_dir().join(format!("goodnotion-pdf-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let pdf_path = dir.join("sample.pdf");
        std::fs::write(
            &pdf_path,
            build_synthetic_pdf(&["Page One", "Page Two"], None),
        )
        .expect("write synthetic pdf");

        let renderer = PlatformPageRenderer;
        let pages = renderer.render_pdf(&pdf_path, 150).expect("render pdf");
        assert_eq!(pages.len(), 2);
        for (idx, page) in pages.iter().enumerate() {
            assert_eq!(page.page_number, idx + 1);
            assert!(page.png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert_eq!(page.blake3.len(), 64);
        }
        assert_ne!(pages[0].blake3, pages[1].blake3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn renders_rotated_page_with_swapped_dimensions_and_visible_content() {
        let dir =
            std::env::temp_dir().join(format!("goodnotion-pdf-rotate-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let pdf_path = dir.join("rotated.pdf");
        std::fs::write(
            &pdf_path,
            build_synthetic_pdf(&["Rotated Content"], Some(90)),
        )
        .expect("write rotated pdf");

        let renderer = PlatformPageRenderer;
        let pages = renderer.render_pdf(&pdf_path, 72).expect("render rotated");
        assert_eq!(pages.len(), 1);

        let decoder = png::Decoder::new(std::io::Cursor::new(&pages[0].png_bytes));
        let mut reader = decoder.read_info().expect("read png header");
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).expect("decode png");

        assert_eq!(info.width, 792);
        assert_eq!(info.height, 612);
        assert!(info.width > info.height);
        let has_non_white = buf[..info.buffer_size()]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] < 255 || px[1] < 255 || px[2] < 255);
        assert!(has_non_white, "rotated page rendered completely white");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn refuses_page_exceeding_10000_px_limit() {
        let dir =
            std::env::temp_dir().join(format!("goodnotion-pdf-limit-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let pdf_path = dir.join("huge.pdf");
        std::fs::write(&pdf_path, build_synthetic_pdf(&["Too Big"], None))
            .expect("write synthetic pdf");

        let renderer = PlatformPageRenderer;
        let err = renderer.render_pdf(&pdf_path, 2000).unwrap_err();
        assert!(
            matches!(err, PdfError::RenderFailed { page: 1, .. }),
            "expected RenderFailed for page 1, got: {err:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
