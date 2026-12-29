use serde::{Deserialize, Serialize};
use std::fmt::Write;

/// Metadata for a rendered PDF page. Contains no recognized text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageMeta {
    pub page: usize,
    pub source_pdf: String,
    pub pdf_page: usize,
    pub blake3: String,
    pub png_file: String,
}

/// Per-page OCR metrics for one engine. Contains no recognized text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EnginePageResult {
    pub page: usize,
    pub seconds: f64,
    pub characters: usize,
    pub confidence: Option<f32>,
    pub cer: Option<f64>,
    pub error: Option<String>,
}

/// Aggregated metrics for one OCR engine across all pages.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EngineReport {
    pub id: String,
    pub slug: String,
    pub mean_cer: Option<f64>,
    pub missing_references: Vec<usize>,
    pub pages: Vec<EnginePageResult>,
}

/// Complete F0 benchmark report. Never stores recognized note text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct F0Report {
    pub dpi: u32,
    pub pages: Vec<PageMeta>,
    pub engines: Vec<EngineReport>,
}

impl F0Report {
    /// Renders a Markdown summary of the F0 benchmark without any note text.
    pub fn to_markdown(&self) -> String {
        let mut md = String::new();
        let _ = writeln!(md, "# F0 OCR Benchmark Report\n");
        let _ = writeln!(md, "- DPI: {}", self.dpi);
        let _ = writeln!(md, "- Total pages: {}\n", self.pages.len());

        let _ = writeln!(md, "## Engine Summary\n");
        let _ = writeln!(
            md,
            "| Engine | Slug | Pages OK | Failed | Total Seconds | Mean CER |"
        );
        let _ = writeln!(md, "| --- | --- | ---: | ---: | ---: | ---: |");

        for eng in &self.engines {
            let ok = eng.pages.iter().filter(|p| p.error.is_none()).count();
            let failed = eng.pages.len() - ok;
            let total_sec: f64 = eng.pages.iter().map(|p| p.seconds).sum();
            let mean_cer = eng
                .mean_cer
                .map(|c| format!("{:.4}", c))
                .unwrap_or_else(|| "-".to_string());
            let _ = writeln!(
                md,
                "| `{}` | `{}` | {} | {} | {:.2} | {} |",
                eng.id, eng.slug, ok, failed, total_sec, mean_cer
            );
        }

        for eng in &self.engines {
            let _ = writeln!(md, "\n## Engine: `{}`\n", eng.id);
            if !eng.missing_references.is_empty() {
                let missing: Vec<String> = eng
                    .missing_references
                    .iter()
                    .map(|p| format!("{p:02}"))
                    .collect();
                let _ = writeln!(md, "Missing references for pages: {}\n", missing.join(", "));
            }
            let _ = writeln!(
                md,
                "| Page | Seconds | Characters | Confidence | CER | Error |"
            );
            let _ = writeln!(md, "| ---: | ---: | ---: | ---: | ---: | --- |");
            for p in &eng.pages {
                let conf = p
                    .confidence
                    .map(|c| format!("{:.3}", c))
                    .unwrap_or_else(|| "-".to_string());
                let cer_str = p
                    .cer
                    .map(|c| format!("{:.4}", c))
                    .unwrap_or_else(|| "-".to_string());
                let err_str = p
                    .error
                    .as_deref()
                    .map(sanitize_markdown_cell)
                    .unwrap_or_else(|| "-".to_string());
                let _ = writeln!(
                    md,
                    "| {:02} | {:.2} | {} | {} | {} | {} |",
                    p.page, p.seconds, p.characters, conf, cer_str, err_str
                );
            }
        }

        md
    }
}

fn sanitize_markdown_cell(value: &str) -> String {
    value
        .replace("\r\n", " ")
        .replace(['\n', '\r'], " ")
        .replace('|', "\\|")
}

#[cfg(test)]
mod tests {
    use super::{EnginePageResult, EngineReport, F0Report, PageMeta};

    #[test]
    fn report_contains_no_recognized_text() {
        let secret_note = "PRIVATE HANDWRITTEN SECRET CONTENT";
        let report = F0Report {
            dpi: 200,
            pages: vec![PageMeta {
                page: 1,
                source_pdf: "note.pdf".to_string(),
                pdf_page: 1,
                blake3: "abc123".to_string(),
                png_file: "pages/page-01.png".to_string(),
            }],
            engines: vec![EngineReport {
                id: "vision".to_string(),
                slug: "vision".to_string(),
                mean_cer: Some(0.05),
                missing_references: vec![],
                pages: vec![EnginePageResult {
                    page: 1,
                    seconds: 0.42,
                    characters: secret_note.chars().count(),
                    confidence: Some(0.95),
                    cer: Some(0.05),
                    error: None,
                }],
            }],
        };

        let json = serde_json::to_string_pretty(&report).expect("serialize report");
        let md = report.to_markdown();

        assert!(!json.contains(secret_note));
        assert!(!md.contains(secret_note));
        assert!(md.contains("0.0500"));
        assert!(md.contains("vision"));
    }

    #[test]
    fn markdown_escapes_pipes_and_newlines_in_errors() {
        let report = F0Report {
            dpi: 200,
            pages: vec![PageMeta {
                page: 1,
                source_pdf: "note.pdf".to_string(),
                pdf_page: 1,
                blake3: "abc123".to_string(),
                png_file: "pages/page-01.png".to_string(),
            }],
            engines: vec![EngineReport {
                id: "ollama:qwen3-vl:8b".to_string(),
                slug: "ollama_qwen3-vl_8b".to_string(),
                mean_cer: None,
                missing_references: vec![],
                pages: vec![EnginePageResult {
                    page: 1,
                    seconds: 1.25,
                    characters: 0,
                    confidence: None,
                    cer: None,
                    error: Some("failed | with\nnewline\r\nand | pipes".to_string()),
                }],
            }],
        };

        let md = report.to_markdown();
        let row = md
            .lines()
            .find(|l| l.starts_with("| 01 |"))
            .expect("page 1 table row");
        assert!(row.ends_with("| failed \\| with newline and \\| pipes |"));
        // Unescaped pipes should only be the 7 table column delimiters.
        let unescaped_pipes = row.replace("\\|", "").matches('|').count();
        assert_eq!(unescaped_pipes, 7);
    }
}
