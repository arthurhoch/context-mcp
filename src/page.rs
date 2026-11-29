use schemars::JsonSchema;
use serde::Serialize;

use crate::{
    error::{Error, Result},
    model::Pagination,
    policy::digest,
};

// The protocol also returns a text copy for clients that only support text.
pub const MAX_PAYLOAD: usize = 16_384;

#[derive(Serialize, JsonSchema)]
pub struct Page<T, M> {
    pub meta: M,
    pub items: Vec<T>,
    pub truncated: bool,
    pub next_cursor: Option<String>,
    pub limit_reason: Option<&'static str>,
}

pub struct Window {
    pub offset: i64,
    pub limit: usize,
    scope: String,
}

impl Window {
    pub fn new(request: Pagination, scope: &impl Serialize) -> Result<Self> {
        let limit = request.limit.unwrap_or(12);
        if !(1..=50).contains(&limit) {
            return Err(Error::invalid("limit must be between 1 and 50."));
        }
        let scope =
            digest(&serde_json::to_vec(scope).map_err(|_| serialization_error())?)[..16].to_owned();
        let boundary = || {
            Error::new(
                "INVALID_CURSOR",
                "The cursor is invalid or its results changed. Restart from the first page.",
            )
        };
        let offset = match request.cursor {
            None => 0,
            Some(cursor) => {
                let (offset, cursor_scope) = cursor.split_once('.').ok_or_else(boundary)?;
                if cursor_scope != scope || offset.len() > 15 {
                    return Err(boundary());
                }
                offset
                    .parse::<i64>()
                    .ok()
                    .filter(|value| *value > 0)
                    .ok_or_else(boundary)?
            }
        };
        Ok(Self {
            offset,
            limit,
            scope,
        })
    }

    pub fn fetch(&self) -> i64 {
        self.limit as i64 + 1
    }

    pub fn page<T: Serialize, M: Serialize>(
        self,
        meta: M,
        candidates: Vec<T>,
    ) -> Result<Page<T, M>> {
        let mut page = Page {
            meta,
            items: Vec::new(),
            truncated: true,
            next_cursor: Some(format!("{}.{}", self.offset + self.fetch(), self.scope)),
            limit_reason: Some("MAX_BYTES"),
        };
        let mut bytes = encoded_bytes(&page)?;
        for item in candidates {
            if page.items.len() == self.limit {
                page.limit_reason = Some("MAX_ITEMS");
                break;
            }
            bytes += encoded_bytes(&item)? + 1;
            if bytes > MAX_PAYLOAD {
                if page.items.is_empty() {
                    return Err(Error::new(
                        "RESULT_LIMIT",
                        "A single result exceeds the response byte budget.",
                    ));
                }
                break;
            }
            page.items.push(item);
        }
        // A page ending at exactly the limit only continues when a later row exists.
        let returned = page.items.len();
        page.truncated = bytes > MAX_PAYLOAD || page.limit_reason == Some("MAX_ITEMS");
        if page.truncated {
            page.next_cursor = Some(format!("{}.{}", self.offset + returned as i64, self.scope));
        } else {
            page.next_cursor = None;
            page.limit_reason = None;
        }
        Ok(page)
    }
}

fn encoded_bytes(value: &impl Serialize) -> Result<usize> {
    Ok(serde_json::to_vec(value)
        .map_err(|_| serialization_error())?
        .len())
}

pub fn serialization_error() -> Error {
    Error::new("SERIALIZATION_ERROR", "Could not encode the result.")
}
