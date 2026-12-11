use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Deserialize, Serialize)]
pub(crate) struct Picture {
    pub hash: String,
    scope: String,
    pub mime: String,
    pub size: usize,
}

impl Picture {
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        let picture: Self = Self::deserialize(value).ok()?;
        (is_hex32(&picture.hash)
            && is_hex32(&picture.scope)
            && matches!(
                picture.mime.as_str(),
                "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "image/avif"
            )
            && (1..=5 * 1024 * 1024).contains(&picture.size))
        .then_some(picture)
    }

    pub(crate) fn scope_bytes(&self) -> Option<[u8; 32]> {
        data_encoding::HEXLOWER
            .decode(self.scope.as_bytes())
            .ok()?
            .try_into()
            .ok()
    }
}

fn is_hex32(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
