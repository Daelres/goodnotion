//! OCR engine abstraction and implementations (Apple Vision and local Ollama).

pub mod ollama;
#[cfg(target_os = "macos")]
pub mod vision;

use thiserror::Error;

/// Result of recognizing a single page image.
#[derive(Debug, Clone, PartialEq)]
pub struct Recognition {
    pub text: String,
    pub confidence: Option<f32>,
}

/// Errors returned by OCR engines.
#[derive(Debug, Error)]
pub enum OcrError {
    #[error("unknown OCR engine '{0}' (expected 'vision' or 'ollama:<model>')")]
    UnknownEngine(String),
    #[error("invalid Ollama endpoint '{0}': only loopback hosts are allowed")]
    NonLoopbackEndpoint(String),
    #[error("Ollama is not running at {endpoint} ({reason}); start it with `ollama serve`")]
    OllamaNotRunning { endpoint: String, reason: String },
    #[error("Ollama model '{model}' is not pulled; run `ollama pull {model}`")]
    ModelNotPulled { model: String },
    #[error("Ollama request failed with HTTP {status}: {message}")]
    OllamaHttp { status: u16, message: String },
    #[error("Ollama response could not be parsed: {0}")]
    InvalidResponse(String),
    #[error(
        "Ollama model '{model}' returned empty or truncated output (done_reason: {done_reason})"
    )]
    EmptyOrTruncatedOutput { model: String, done_reason: String },
    #[error("Apple Vision OCR is only supported on macOS")]
    UnsupportedPlatform,
    #[error("Vision OCR failed: {0}")]
    VisionFailed(String),
    #[error("HTTP client error: {0}")]
    Client(String),
}

/// OCR engine interface.
pub trait Engine {
    fn id(&self) -> String;
    fn recognize(&self, png: &[u8]) -> Result<Recognition, OcrError>;
}

/// Constructs an OCR engine from its CLI identifier (`vision` or `ollama:<model>`).
pub fn build_engine(id: &str) -> Result<Box<dyn Engine>, OcrError> {
    if id == "vision" {
        #[cfg(target_os = "macos")]
        {
            Ok(Box::new(vision::VisionEngine))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(OcrError::UnsupportedPlatform)
        }
    } else if let Some(model) = id.strip_prefix("ollama:") {
        if model.trim().is_empty() {
            return Err(OcrError::UnknownEngine(id.to_string()));
        }
        Ok(Box::new(ollama::OllamaEngine::new(model)?))
    } else {
        Err(OcrError::UnknownEngine(id.to_string()))
    }
}
