use clap::{Args, Parser, Subcommand};
use goodnotion_core::{EnginePageResult, EngineReport, F0Report, PageMeta, cer, engine_slug};
use goodnotion_ocr::{Engine, OcrError, build_engine};
use goodnotion_pdf::{PageRenderer, PlatformPageRenderer};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use thiserror::Error;

const DEFAULT_ENGINES: &[&str] = &[
    "vision",
    "ollama:qwen3-vl:8b-instruct",
    "ollama:deepseek-ocr",
];

#[derive(Parser)]
#[command(
    name = "goodnotion",
    version,
    about = "GoodNotes notebooks to Notion, locally"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Phase F0 OCR quality benchmark commands.
    F0(F0Args),
    /// Initialize configuration (not implemented yet).
    Init,
    /// Run sync pipeline (not implemented yet).
    Run,
    /// Show sync status (not implemented yet).
    Status,
    /// Manage background schedule (not implemented yet).
    Schedule,
    /// Check local environment (not implemented yet).
    Doctor,
}

#[derive(Args)]
struct F0Args {
    #[command(subcommand)]
    command: F0Command,
}

#[derive(Subcommand)]
enum F0Command {
    /// Render PDFs and run OCR engines on each page.
    Run {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long = "engine")]
        engines: Vec<String>,
        #[arg(long, default_value_t = 200)]
        dpi: u32,
    },
    /// Score OCR outputs against manual reference transcriptions.
    Score {
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        reference: PathBuf,
    },
}

#[derive(Debug, Error)]
enum CliError {
    #[error("refusing --output inside a Git working tree: {0}")]
    OutputInsideGit(PathBuf),
    #[error("input directory does not exist or is not a directory: {0}")]
    InvalidInputDir(PathBuf),
    #[error("no PDF files found in {0}")]
    NoPdfsFound(PathBuf),
    #[error("engines '{first}' and '{second}' both map to output directory '{slug}'")]
    CollidingEngineSlug {
        first: String,
        second: String,
        slug: String,
    },
    #[error("engine '{engine_id}' maps to reserved output directory 'pages'")]
    ReservedEngineSlug { engine_id: String },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("PDF error: {0}")]
    Pdf(#[from] goodnotion_pdf::PdfError),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::F0(f0) => match run_f0(f0) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::from(1)
            }
        },
        Command::Init | Command::Run | Command::Status | Command::Schedule | Command::Doctor => {
            eprintln!("not implemented yet");
            ExitCode::from(1)
        }
    }
}

fn run_f0(f0: F0Args) -> Result<(), CliError> {
    match f0.command {
        F0Command::Run {
            input,
            output,
            engines,
            dpi,
        } => f0_run(&input, &output, &engines, dpi),
        F0Command::Score { output, reference } => f0_score(&output, &reference),
    }
}

fn is_inside_git_worktree(path: &Path) -> Result<bool, CliError> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };

    // Walk up to the nearest existing ancestor so symlinks are resolved too.
    let mut existing = abs.as_path();
    while !existing.exists() {
        match existing.parent() {
            Some(parent) => existing = parent,
            None => break,
        }
    }
    let resolved = if existing.exists() {
        fs::canonicalize(existing)?
    } else {
        abs
    };

    Ok(resolved
        .ancestors()
        .any(|ancestor| ancestor.join(".git").exists()))
}

fn collect_sorted_pdfs(input_dir: &Path) -> Result<Vec<PathBuf>, CliError> {
    if !input_dir.is_dir() {
        return Err(CliError::InvalidInputDir(input_dir.to_path_buf()));
    }

    let mut pdfs: Vec<PathBuf> = fs::read_dir(input_dir)?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        })
        .collect();

    pdfs.sort_by(|a, b| a.file_name().cmp(&b.file_name()));

    if pdfs.is_empty() {
        return Err(CliError::NoPdfsFound(input_dir.to_path_buf()));
    }

    Ok(pdfs)
}

fn page_filename(page_num: usize, ext: &str) -> String {
    format!("page-{page_num:02}.{ext}")
}

fn validate_engine_slugs(engine_ids: &[String]) -> Result<(), CliError> {
    let mut seen: HashMap<String, &str> = HashMap::with_capacity(engine_ids.len());
    for engine_id in engine_ids {
        let slug = engine_slug(engine_id);
        let key = slug.to_ascii_lowercase();
        if key == "pages" {
            return Err(CliError::ReservedEngineSlug {
                engine_id: engine_id.clone(),
            });
        }
        if let Some(first) = seen.insert(key, engine_id.as_str()) {
            return Err(CliError::CollidingEngineSlug {
                first: first.to_string(),
                second: engine_id.clone(),
                slug,
            });
        }
    }
    Ok(())
}

fn f0_run(input: &Path, output: &Path, engines: &[String], dpi: u32) -> Result<(), CliError> {
    if is_inside_git_worktree(output)? {
        return Err(CliError::OutputInsideGit(output.to_path_buf()));
    }

    let engine_ids: Vec<String> = if engines.is_empty() {
        DEFAULT_ENGINES.iter().map(|s| (*s).to_string()).collect()
    } else {
        engines.to_vec()
    };
    validate_engine_slugs(&engine_ids)?;

    let pdfs = collect_sorted_pdfs(input)?;
    let pages_dir = output.join("pages");
    fs::create_dir_all(&pages_dir)?;

    let renderer = PlatformPageRenderer;
    let mut rendered_pages = Vec::new();
    let mut page_metas = Vec::new();
    let mut global_page = 0usize;

    for pdf_path in &pdfs {
        let source_pdf = pdf_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.pdf")
            .to_string();

        let pages = renderer.render_pdf(pdf_path, dpi)?;
        for page in pages {
            global_page += 1;
            let file_name = page_filename(global_page, "png");
            let rel_path = format!("pages/{file_name}");
            fs::write(pages_dir.join(&file_name), &page.png_bytes)?;

            page_metas.push(PageMeta {
                page: global_page,
                source_pdf: source_pdf.clone(),
                pdf_page: page.page_number,
                blake3: page.blake3,
                png_file: rel_path,
            });
            rendered_pages.push((global_page, page.png_bytes));
        }
    }

    let mut engine_reports = Vec::with_capacity(engine_ids.len());
    for engine_id in engine_ids {
        let report = evaluate_engine_pages(
            &engine_id,
            build_engine(&engine_id),
            &rendered_pages,
            output,
        )?;
        engine_reports.push(report);
    }

    let report = F0Report {
        dpi,
        pages: page_metas,
        engines: engine_reports,
    };

    write_report(output, &report)?;
    println!(
        "f0 run complete: {} pages, {} engines -> {}",
        report.pages.len(),
        report.engines.len(),
        output.display()
    );
    Ok(())
}

fn f0_score(output: &Path, reference: &Path) -> Result<(), CliError> {
    let report_path = output.join("report.json");
    let raw = fs::read_to_string(&report_path)?;
    let mut report: F0Report = serde_json::from_str(&raw)?;

    for eng in &mut report.engines {
        let mut missing = Vec::new();
        let mut cer_sum = 0.0f64;
        let mut cer_count = 0usize;

        for page_res in &mut eng.pages {
            let txt_name = page_filename(page_res.page, "txt");
            let ref_path = reference.join(&txt_name);
            if !ref_path.is_file() {
                missing.push(page_res.page);
                page_res.cer = None;
                continue;
            }

            if page_res.error.is_some() {
                page_res.cer = None;
                continue;
            }

            let hyp_path = output.join(&eng.slug).join(&txt_name);
            if !hyp_path.is_file() {
                page_res.cer = None;
                continue;
            }

            let ref_text = fs::read_to_string(&ref_path)?;
            let hyp_text = fs::read_to_string(&hyp_path)?;
            let page_cer = cer(&ref_text, &hyp_text);
            page_res.cer = Some(page_cer);
            cer_sum += page_cer;
            cer_count += 1;
        }

        eng.missing_references = missing;
        eng.mean_cer = if cer_count > 0 {
            Some(cer_sum / cer_count as f64)
        } else {
            None
        };
    }

    write_report(output, &report)?;
    println!("f0 score complete -> {}", output.display());
    Ok(())
}

fn write_report(output: &Path, report: &F0Report) -> Result<(), CliError> {
    let json = serde_json::to_string_pretty(report)?;
    fs::write(output.join("report.json"), json)?;
    fs::write(output.join("report.md"), report.to_markdown())?;
    Ok(())
}

fn remove_stale_txt(engine_dir: &Path, page_num: usize) -> Result<(), CliError> {
    let txt_path = engine_dir.join(page_filename(page_num, "txt"));
    match fs::remove_file(txt_path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

fn evaluate_engine_pages(
    engine_id: &str,
    engine_result: Result<Box<dyn Engine>, OcrError>,
    rendered_pages: &[(usize, Vec<u8>)],
    output: &Path,
) -> Result<EngineReport, CliError> {
    let slug = engine_slug(engine_id);
    let engine_dir = output.join(&slug);
    fs::create_dir_all(&engine_dir)?;

    let mut page_results = Vec::with_capacity(rendered_pages.len());
    match engine_result {
        Ok(engine) => {
            for (page_num, png_bytes) in rendered_pages {
                let start = Instant::now();
                match engine.recognize(png_bytes) {
                    Ok(rec) => {
                        let seconds = start.elapsed().as_secs_f64();
                        let characters = rec.text.chars().count();
                        let txt_name = page_filename(*page_num, "txt");
                        fs::write(engine_dir.join(txt_name), rec.text.as_bytes())?;
                        page_results.push(EnginePageResult {
                            page: *page_num,
                            seconds,
                            characters,
                            confidence: rec.confidence,
                            cer: None,
                            error: None,
                        });
                    }
                    Err(err) => {
                        remove_stale_txt(&engine_dir, *page_num)?;
                        let seconds = start.elapsed().as_secs_f64();
                        page_results.push(EnginePageResult {
                            page: *page_num,
                            seconds,
                            characters: 0,
                            confidence: None,
                            cer: None,
                            error: Some(err.to_string()),
                        });
                    }
                }
            }
        }
        Err(err) => {
            let err_msg = err.to_string();
            for (page_num, _) in rendered_pages {
                remove_stale_txt(&engine_dir, *page_num)?;
                page_results.push(EnginePageResult {
                    page: *page_num,
                    seconds: 0.0,
                    characters: 0,
                    confidence: None,
                    cer: None,
                    error: Some(err_msg.clone()),
                });
            }
        }
    }

    Ok(EngineReport {
        id: engine_id.to_string(),
        slug,
        mean_cer: None,
        missing_references: Vec::new(),
        pages: page_results,
    })
}

#[cfg(test)]
mod tests {
    use super::{CliError, f0_run, is_inside_git_worktree};
    use std::fs;

    #[cfg(target_os = "macos")]
    fn build_synthetic_pdf(text: &str) -> Vec<u8> {
        let escaped = text
            .replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)");
        let stream = format!("BT /F1 24 Tf 72 720 Td ({escaped}) Tj ET\n");
        let objs = [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n".to_string(),
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n".to_string(),
            format!("4 0 obj\n<< /Length {} >>\nstream\n{stream}endstream\nendobj\n", stream.len()),
            "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for obj in &objs {
            offsets.push(pdf.len());
            pdf.extend_from_slice(obj.as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes(),
        );
        for off in offsets {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn refuses_output_inside_git_worktree() {
        let base = std::env::temp_dir().join(format!("goodnotion-git-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let repo = base.join("repo");
        fs::create_dir_all(repo.join(".git")).expect("create .git");
        let nested = repo.join("sub/out");

        assert!(is_inside_git_worktree(&nested).expect("check"));

        let input_dir = base.join("in");
        fs::create_dir_all(&input_dir).expect("create input");
        let err = f0_run(&input_dir, &nested, &["vision".to_string()], 150).unwrap_err();
        assert!(matches!(err, CliError::OutputInsideGit(_)));

        let outside = base.join("outside-out");
        assert!(!is_inside_git_worktree(&outside).expect("check outside"));

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn vision_smoke_test_on_synthetic_pdf() {
        let base =
            std::env::temp_dir().join(format!("goodnotion-vision-smoke-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let input = base.join("in");
        let output = base.join("out");
        fs::create_dir_all(&input).expect("create input");

        let marker = "GOODNOTION SMOKE 2026";
        fs::write(input.join("01.pdf"), build_synthetic_pdf(marker)).expect("write pdf");

        f0_run(&input, &output, &["vision".to_string()], 200).expect("f0 run");

        assert!(output.join("pages/page-01.png").is_file());
        let report_json = fs::read_to_string(output.join("report.json")).expect("read json");
        let report_md = fs::read_to_string(output.join("report.md")).expect("read md");
        assert!(
            output.join("vision/page-01.txt").is_file(),
            "missing vision/page-01.txt; report.json:\n{report_json}"
        );
        let txt = fs::read_to_string(output.join("vision/page-01.txt")).expect("read txt");
        assert!(
            txt.to_uppercase().contains("GOODNOTION"),
            "unexpected vision output: {txt}"
        );
        assert!(!report_json.contains(marker));
        assert!(!report_md.contains(marker));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn engine_error_removes_stale_txt_file() {
        struct FailingEngine;
        impl goodnotion_ocr::Engine for FailingEngine {
            fn id(&self) -> String {
                "ollama:qwen3-vl:8b-instruct".to_string()
            }
            fn recognize(
                &self,
                _png: &[u8],
            ) -> Result<goodnotion_ocr::Recognition, goodnotion_ocr::OcrError> {
                Err(goodnotion_ocr::OcrError::EmptyOrTruncatedOutput {
                    model: "qwen3-vl:8b-instruct".to_string(),
                    done_reason: "length".to_string(),
                })
            }
        }

        let base =
            std::env::temp_dir().join(format!("goodnotion-stale-txt-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let engine_dir = base.join("ollama-qwen3-vl-8b-instruct");
        fs::create_dir_all(&engine_dir).expect("create engine dir");

        let stale_file = engine_dir.join("page-01.txt");
        fs::write(&stale_file, "stale text from previous run").expect("write stale");
        assert!(stale_file.is_file());

        let report = super::evaluate_engine_pages(
            "ollama:qwen3-vl:8b-instruct",
            Ok(Box::new(FailingEngine)),
            &[(1, b"PNG".to_vec())],
            &base,
        )
        .expect("evaluate");

        assert!(!stale_file.exists(), "stale .txt file should be removed");
        assert_eq!(report.pages.len(), 1);
        assert!(report.pages[0].error.is_some());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn f0_run_rejects_colliding_distinct_engine_slugs_without_creating_output() {
        let base = std::env::temp_dir().join(format!(
            "goodnotion-slug-collision-distinct-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let input = base.join("in");
        let output = base.join("out");
        fs::create_dir_all(&input).expect("create input");

        let engines = vec!["ollama:a/b:c".to_string(), "ollama:a-b:c".to_string()];
        let err = f0_run(&input, &output, &engines, 200).unwrap_err();
        let msg = err.to_string();
        assert!(matches!(err, CliError::CollidingEngineSlug { .. }));
        assert!(msg.contains("ollama:a/b:c"), "missing first id: {msg}");
        assert!(msg.contains("ollama:a-b:c"), "missing second id: {msg}");
        assert!(!output.exists(), "output directory must not be created");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn f0_run_rejects_case_only_slug_collision_without_creating_output() {
        let base = std::env::temp_dir().join(format!(
            "goodnotion-slug-collision-case-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let input = base.join("in");
        let output = base.join("out");
        fs::create_dir_all(&input).expect("create input");

        let engines = vec!["Vision".to_string(), "vision".to_string()];
        let err = f0_run(&input, &output, &engines, 200).unwrap_err();
        let msg = err.to_string();
        assert!(matches!(err, CliError::CollidingEngineSlug { .. }));
        assert!(msg.contains("Vision"), "missing first id: {msg}");
        assert!(msg.contains("vision"), "missing second id: {msg}");
        assert!(!output.exists(), "output directory must not be created");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn f0_run_rejects_repeated_engine_id_without_creating_output() {
        let base = std::env::temp_dir().join(format!(
            "goodnotion-slug-collision-repeat-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let input = base.join("in");
        let output = base.join("out");
        fs::create_dir_all(&input).expect("create input");

        let engines = vec!["vision".to_string(), "vision".to_string()];
        let err = f0_run(&input, &output, &engines, 200).unwrap_err();
        let msg = err.to_string();
        assert!(matches!(err, CliError::CollidingEngineSlug { .. }));
        assert!(msg.contains("vision"), "missing engine id: {msg}");
        assert!(!output.exists(), "output directory must not be created");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn f0_run_rejects_reserved_pages_slug_case_insensitively() {
        let base = std::env::temp_dir().join(format!(
            "goodnotion-slug-reserved-pages-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let input = base.join("in");
        let output = base.join("out");
        fs::create_dir_all(&input).expect("create input");

        for engine in ["pages", "Pages"] {
            let err = f0_run(&input, &output, &[engine.to_string()], 200).unwrap_err();
            let msg = err.to_string();
            assert!(matches!(err, CliError::ReservedEngineSlug { .. }));
            assert!(msg.contains(engine), "missing engine id: {msg}");
            assert!(!output.exists(), "output directory must not be created");
        }

        let _ = fs::remove_dir_all(&base);
    }
}
