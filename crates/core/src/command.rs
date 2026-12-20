use serde::{Serialize, de::DeserializeOwned};
use utoipa::ToSchema;

use crate::error::CommandError;

pub const ZERO_ID: &str = "00000000000000000000000000000000";

pub fn valid_hex_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn valid_object_id(id: &str) -> bool {
    valid_hex_id(id) && id != ZERO_ID
}

pub trait Command: DeserializeOwned + Serialize + ToSchema {
    const NAME: &'static str;
    type Output: Serialize + ToSchema;
}

pub type CommandResult<T> = Result<T, CommandError>;
