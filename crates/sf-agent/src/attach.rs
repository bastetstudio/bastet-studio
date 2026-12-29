//! Files the user attaches to a message: pictures Claude sees, with the path its tools take.

use base64::Engine;
use serde_json::{json, Value};

/// An attached image, or a video as stills from it (made by `sf_services::attach`).
#[derive(Debug, Clone, PartialEq)]
pub struct Attachment {
    /// What it is and where, e.g. `image "card.png" (1200×800)`.
    pub about: String,
    /// Path on this computer, for `add_overlay` and `import_file`.
    pub path: String,
    /// JPEG pictures of it.
    pub images: Vec<Vec<u8>>,
}

impl Attachment {
    /// The content blocks of a user message.
    pub fn blocks(&self) -> Vec<Value> {
        let mut out = vec![json!({ "type": "text", "text": format!("<attachment>{} at {}</attachment>", self.about, self.path) })];
        out.extend(self.images.iter().map(|jpg| image_block(jpg)));
        out
    }
}

pub(crate) fn image_block(jpg: &[u8]) -> Value {
    json!({ "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": base64::engine::general_purpose::STANDARD.encode(jpg) } })
}
