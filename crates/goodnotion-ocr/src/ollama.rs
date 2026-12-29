use crate::{Engine, OcrError, Recognition};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:11434/api/generate";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Ollama's `/api/generate` prepends the `<image>` token before `prompt` when
/// `images` is provided. DeepSeek-OCR expects `<image>\nFree OCR.`, so a
/// leading newline is included here.
const DEEPSEEK_OCR_PROMPT: &str = "\nFree OCR.";

const GENERAL_OCR_PROMPT: &str = "\
Transcribe the handwritten or printed notes in this image into Markdown.\n\
Format mathematical formulas as LaTeX using $$...$$.\n\
Keep the original language of the notes.\n\
Do not correct, translate, summarize, or add anything.";

/// Local Ollama vision-language OCR engine.
#[derive(Debug, Clone)]
pub struct OllamaEngine {
    model: String,
    endpoint: String,
    client: Client,
}

#[derive(Serialize)]
struct GenerateRequest<'a> {
    model: &'a str,
    prompt: &'a str,
    images: [&'a str; 1],
    stream: bool,
    options: GenerateOptions,
}

#[derive(Serialize)]
struct GenerateOptions {
    temperature: f32,
}

#[derive(Deserialize)]
struct GenerateResponse {
    response: Option<String>,
    done_reason: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct ErrorResponse {
    error: Option<String>,
}

impl OllamaEngine {
    /// Creates an [`OllamaEngine`] targeting the fixed loopback Ollama endpoint.
    pub fn new(model: impl Into<String>) -> Result<Self, OcrError> {
        Self::with_endpoint(model, DEFAULT_ENDPOINT)
    }

    /// Creates an [`OllamaEngine`] targeting a custom loopback endpoint (e.g. for tests).
    pub fn with_endpoint(
        model: impl Into<String>,
        endpoint: impl Into<String>,
    ) -> Result<Self, OcrError> {
        let model = model.into();
        let endpoint = endpoint.into();
        validate_loopback(&endpoint)?;

        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| OcrError::Client(e.to_string()))?;

        Ok(Self {
            model,
            endpoint,
            client,
        })
    }

    fn prompt(&self) -> &'static str {
        if self.model.starts_with("deepseek-ocr") {
            DEEPSEEK_OCR_PROMPT
        } else {
            GENERAL_OCR_PROMPT
        }
    }
}

impl Engine for OllamaEngine {
    fn id(&self) -> String {
        format!("ollama:{}", self.model)
    }

    fn recognize(&self, png: &[u8]) -> Result<Recognition, OcrError> {
        let encoded = STANDARD.encode(png);
        let payload = GenerateRequest {
            model: &self.model,
            prompt: self.prompt(),
            images: [&encoded],
            stream: false,
            options: GenerateOptions { temperature: 0.0 },
        };

        let resp = self
            .client
            .post(&self.endpoint)
            .json(&payload)
            .send()
            .map_err(|err| {
                if err.is_connect() {
                    OcrError::OllamaNotRunning {
                        endpoint: self.endpoint.clone(),
                        reason: err.to_string(),
                    }
                } else {
                    OcrError::Client(err.to_string())
                }
            })?;

        let status = resp.status();
        let body = resp
            .text()
            .map_err(|e| OcrError::InvalidResponse(e.to_string()))?;

        if !status.is_success() {
            let err_msg = serde_json::from_str::<ErrorResponse>(&body)
                .ok()
                .and_then(|e| e.error)
                .unwrap_or_else(|| status.to_string());

            if status.as_u16() == 404 || err_msg.to_ascii_lowercase().contains("not found") {
                return Err(OcrError::ModelNotPulled {
                    model: self.model.clone(),
                });
            }
            return Err(OcrError::OllamaHttp {
                status: status.as_u16(),
                message: err_msg,
            });
        }

        let parsed: GenerateResponse =
            serde_json::from_str(&body).map_err(|e| OcrError::InvalidResponse(e.to_string()))?;

        if let Some(err_msg) = parsed.error {
            if err_msg.to_ascii_lowercase().contains("not found") {
                return Err(OcrError::ModelNotPulled {
                    model: self.model.clone(),
                });
            }
            return Err(OcrError::OllamaHttp {
                status: status.as_u16(),
                message: err_msg,
            });
        }

        let text = parsed.response.ok_or_else(|| {
            OcrError::InvalidResponse("missing 'response' field in Ollama JSON".to_string())
        })?;

        let done_reason = parsed.done_reason.as_deref().unwrap_or("unknown");
        if done_reason == "length" || text.trim().is_empty() {
            return Err(OcrError::EmptyOrTruncatedOutput {
                model: self.model.clone(),
                done_reason: done_reason.to_string(),
            });
        }

        Ok(Recognition {
            text,
            confidence: None,
        })
    }
}

fn validate_loopback(endpoint: &str) -> Result<(), OcrError> {
    let url = reqwest::Url::parse(endpoint)
        .map_err(|_| OcrError::NonLoopbackEndpoint(endpoint.to_string()))?;
    if url.scheme() != "http" {
        return Err(OcrError::NonLoopbackEndpoint(endpoint.to_string()));
    }
    match url.host_str() {
        Some("127.0.0.1") | Some("localhost") | Some("[::1]") => Ok(()),
        _ => Err(OcrError::NonLoopbackEndpoint(endpoint.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::{DEEPSEEK_OCR_PROMPT, OllamaEngine};
    use crate::{Engine, OcrError};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn spawn_fake_server(
        status_line: &'static str,
        body: String,
    ) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake server");
        let addr = listener.local_addr().expect("local addr");
        let url = format!("http://127.0.0.1:{}/api/generate", addr.port());

        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut req_buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = stream.read(&mut tmp).expect("read");
                if n == 0 {
                    break;
                }
                req_buf.extend_from_slice(&tmp[..n]);
                if let Some(headers_end) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&req_buf[..headers_end]);
                    let content_len = headers
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            if k.eq_ignore_ascii_case("content-length") {
                                v.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    let total = headers_end + 4 + content_len;
                    if req_buf.len() >= total {
                        break;
                    }
                }
            }

            let response = format!(
                "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).expect("write");
            String::from_utf8_lossy(&req_buf).to_string()
        });

        (url, handle)
    }

    #[test]
    fn rejects_non_loopback_endpoint() {
        let err = OllamaEngine::with_endpoint("qwen3-vl:8b", "https://example.com/api/generate")
            .unwrap_err();
        assert!(matches!(err, OcrError::NonLoopbackEndpoint(_)));
    }

    #[test]
    fn fake_server_receives_expected_payload_and_returns_text() {
        let (url, handle) = spawn_fake_server(
            "HTTP/1.1 200 OK",
            r#"{"response":"Hello from fake"}"#.to_string(),
        );

        let engine = OllamaEngine::with_endpoint("deepseek-ocr", url).expect("engine");
        let rec = engine.recognize(b"PNGDATA").expect("recognize");
        assert_eq!(rec.text, "Hello from fake");
        assert_eq!(rec.confidence, None);

        let raw_req = handle.join().expect("join");
        let body_start = raw_req.find("\r\n\r\n").expect("headers") + 4;
        let json: serde_json::Value =
            serde_json::from_str(&raw_req[body_start..]).expect("valid json");
        assert_eq!(json["model"], "deepseek-ocr");
        assert_eq!(json["prompt"], DEEPSEEK_OCR_PROMPT);
        assert_eq!(json["stream"], false);
        assert_eq!(json["options"]["temperature"], 0.0);
        assert_eq!(json["images"][0], "UE5HREFUQQ==");
    }

    #[test]
    fn missing_model_returns_clear_error() {
        let (url, _handle) = spawn_fake_server(
            "HTTP/1.1 404 Not Found",
            r#"{"error":"model 'qwen3-vl:8b' not found"}"#.to_string(),
        );
        let engine = OllamaEngine::with_endpoint("qwen3-vl:8b", url).expect("engine");
        let err = engine.recognize(b"PNG").unwrap_err();
        assert!(matches!(err, OcrError::ModelNotPulled { .. }));
    }

    #[test]
    fn done_reason_length_returns_empty_or_truncated_error() {
        let (url, _handle) = spawn_fake_server(
            "HTTP/1.1 200 OK",
            r#"{"response":"partial output","thinking":"secret thought","done_reason":"length"}"#
                .to_string(),
        );
        let engine = OllamaEngine::with_endpoint("qwen3-vl:8b", url).expect("engine");
        let err = engine.recognize(b"PNG").unwrap_err();
        assert!(matches!(
            err,
            OcrError::EmptyOrTruncatedOutput {
                ref model,
                ref done_reason,
            } if model == "qwen3-vl:8b" && done_reason == "length"
        ));
        let msg = err.to_string();
        assert!(msg.contains("qwen3-vl:8b"));
        assert!(msg.contains("length"));
        assert!(!msg.contains("partial output"));
        assert!(!msg.contains("secret thought"));
    }

    #[test]
    fn whitespace_response_returns_empty_or_truncated_error() {
        let (url, _handle) = spawn_fake_server(
            "HTTP/1.1 200 OK",
            r#"{"response":"   \n\t ","done_reason":"stop"}"#.to_string(),
        );
        let engine = OllamaEngine::with_endpoint("qwen3-vl:8b-instruct", url).expect("engine");
        let err = engine.recognize(b"PNG").unwrap_err();
        assert!(matches!(
            err,
            OcrError::EmptyOrTruncatedOutput {
                ref model,
                ref done_reason,
            } if model == "qwen3-vl:8b-instruct" && done_reason == "stop"
        ));
    }
}
