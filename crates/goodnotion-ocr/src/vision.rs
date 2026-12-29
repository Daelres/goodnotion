use crate::{Engine, OcrError, Recognition};
use objc2::rc::Retained;
use objc2::{AnyThread, ClassType};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};

/// Normalized bounding box in Vision coordinates (origin at bottom-left).
#[derive(Debug, Clone, Copy, PartialEq)]
struct VisionBox {
    x: f64,
    y: f64,
    height: f64,
}

impl VisionBox {
    fn y_mid(self) -> f64 {
        self.y + self.height * 0.5
    }
}

/// Sorts items in reading order: top-to-bottom, then left-to-right on the same line.
///
/// Vision coordinates use a bottom-left origin, so larger `y` values are higher on the page.
fn sort_reading_order<T>(items: &mut Vec<(VisionBox, T)>) {
    if items.len() <= 1 {
        return;
    }

    // First sort top-to-bottom by vertical center, then left-to-right.
    items.sort_by(|(a, _), (b, _)| {
        b.y_mid()
            .total_cmp(&a.y_mid())
            .then_with(|| a.x.total_cmp(&b.x))
    });

    // Group consecutive items that share a line (within half the line height),
    // then sort each line left-to-right.
    let mut ordered = Vec::with_capacity(items.len());
    while !items.is_empty() {
        let rep_y = items[0].0.y_mid();
        let rep_h = items[0].0.height.max(0.0);
        let mut line_end = 1;
        while line_end < items.len() {
            let cur_y = items[line_end].0.y_mid();
            let cur_h = items[line_end].0.height.max(0.0);
            let tol = 0.5 * rep_h.max(cur_h);
            if (rep_y - cur_y).abs() <= tol {
                line_end += 1;
            } else {
                break;
            }
        }
        items[..line_end].sort_by(|(a, _), (b, _)| {
            a.x.total_cmp(&b.x)
                .then_with(|| b.y_mid().total_cmp(&a.y_mid()))
        });
        ordered.extend(items.drain(..line_end));
    }
    *items = ordered;
}

/// Apple Vision OCR engine (macOS only).
#[derive(Debug, Default, Clone, Copy)]
pub struct VisionEngine;

impl Engine for VisionEngine {
    fn id(&self) -> String {
        "vision".to_string()
    }

    fn recognize(&self, png: &[u8]) -> Result<Recognition, OcrError> {
        let data = NSData::with_bytes(png);
        let options: Retained<NSDictionary<NSString, objc2::runtime::AnyObject>> =
            NSDictionary::new();

        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &data,
            &options,
        );

        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        let lang_es = NSString::from_str("es-ES");
        let lang_en = NSString::from_str("en-US");
        let languages = NSArray::from_retained_slice(&[lang_es, lang_en]);
        request.setRecognitionLanguages(&languages);
        request.setUsesLanguageCorrection(true);

        let req_ref: &VNRequest = request.as_super().as_super();
        let requests = NSArray::from_slice(&[req_ref]);

        handler
            .performRequests_error(&requests)
            .map_err(|e| OcrError::VisionFailed(e.localizedDescription().to_string()))?;

        let mut observations = Vec::new();
        let mut conf_sum = 0.0f32;
        let mut conf_count = 0usize;

        if let Some(results) = request.results() {
            for obs in results {
                let candidates = obs.topCandidates(1);
                if let Some(top) = candidates.firstObject() {
                    // SAFETY: `obs` is a valid `VNRecognizedTextObservation` returned by Vision.
                    let bbox = unsafe { obs.boundingBox() };
                    let vbox = VisionBox {
                        x: bbox.origin.x,
                        y: bbox.origin.y,
                        height: bbox.size.height,
                    };
                    observations.push((vbox, top.string().to_string()));
                    conf_sum += top.confidence();
                    conf_count += 1;
                }
            }
        }

        sort_reading_order(&mut observations);
        let lines: Vec<String> = observations.into_iter().map(|(_, text)| text).collect();

        let confidence = if conf_count > 0 {
            Some(conf_sum / conf_count as f32)
        } else {
            None
        };

        Ok(Recognition {
            text: lines.join("\n"),
            confidence,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{VisionBox, sort_reading_order};

    #[test]
    fn sorts_top_to_bottom_then_left_to_right_in_vision_coords() {
        let mut items = vec![
            (
                VisionBox {
                    x: 0.55,
                    y: 0.20,
                    height: 0.04,
                },
                "bottom-right",
            ),
            (
                VisionBox {
                    x: 0.10,
                    y: 0.80,
                    height: 0.04,
                },
                "top-left",
            ),
            (
                VisionBox {
                    x: 0.10,
                    y: 0.20,
                    height: 0.04,
                },
                "bottom-left",
            ),
            (
                VisionBox {
                    x: 0.55,
                    y: 0.80,
                    height: 0.04,
                },
                "top-right",
            ),
        ];

        sort_reading_order(&mut items);
        let texts: Vec<&str> = items.into_iter().map(|(_, t)| t).collect();
        assert_eq!(
            texts,
            vec!["top-left", "top-right", "bottom-left", "bottom-right"]
        );
    }

    #[test]
    fn groups_slightly_tilted_items_on_same_line_left_to_right() {
        let mut items = vec![
            (
                VisionBox {
                    x: 0.60,
                    y: 0.71,
                    height: 0.05,
                },
                "second-on-line1",
            ),
            (
                VisionBox {
                    x: 0.10,
                    y: 0.70,
                    height: 0.05,
                },
                "first-on-line1",
            ),
            (
                VisionBox {
                    x: 0.10,
                    y: 0.50,
                    height: 0.05,
                },
                "line2",
            ),
        ];

        sort_reading_order(&mut items);
        let texts: Vec<&str> = items.into_iter().map(|(_, t)| t).collect();
        assert_eq!(texts, vec!["first-on-line1", "second-on-line1", "line2"]);
    }
}
