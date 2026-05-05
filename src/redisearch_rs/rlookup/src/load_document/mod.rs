/*
 * Copyright (c) 2006-Present, Redis Ltd.
 * All rights reserved.
 *
 * Licensed under your choice of the Redis Source Available License 2.0
 * (RSALv2); or (b) the Server Side Public License v1 (SSPLv1); or (c) the
 * GNU Affero General Public License v3 (AGPLv3).
*/

#![allow(dead_code, reason = "used by later PRs")]

mod hash;
mod json;

pub use hash::HashFormat;
pub use json::JsonFormat;

use std::ffi::CStr;
use std::ops::Deref;
use std::ptr;
use std::ptr::NonNull;

use crate::{RLookup, RLookupKey, RLookupKeyFlag, RLookupRow};
use document_metadata::DocumentMetadata;
use query_error::QueryErrorCode;
use redis_module::RedisString;
use sorting_vector::RSSortingVector;

const UNDERSCORE_KEY: &CStr = c"__key";

#[derive(Debug, thiserror::Error)]
pub enum LoadFieldError {
    /// `RedisModule_OpenKey` / `japi->openKeyWithFlags` returned NULL.
    #[error("document key does not exist")]
    KeyNotFound,

    /// Key exists but is not a hash.
    #[error("document key has the wrong type")]
    WrongHashKeyType,

    /// Failed to open the underlying redis key.
    #[error("Redis API error: {0}")]
    Redis(redis_module::RedisError),

    /// Failed to serialize JSON value to string.
    #[error(transparent)]
    JsonSerialization(#[from] redis_json_api::SerializeError),
}

// TODO remove once upstream redis_module::RedisError implements std::error::Error
impl From<redis_module::RedisError> for LoadFieldError {
    fn from(err: redis_module::RedisError) -> Self {
        Self::Redis(err)
    }
}

impl LoadFieldError {
    pub const fn to_query_error_code(&self) -> QueryErrorCode {
        match self {
            Self::KeyNotFound => QueryErrorCode::NoDoc,
            Self::WrongHashKeyType => QueryErrorCode::RedisKeyType,
            Self::Redis(_) | Self::JsonSerialization(_) => QueryErrorCode::Generic,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LoadAllError {
    /// `RedisModule_OpenKey` / `japi->openKeyWithFlags` returned NULL.
    #[error("document key is missing or has the wrong type")]
    KeyNotFound,

    /// `japi->get(jsonRoot, "$")` returned NULL.
    #[error("JSON document has no root value")]
    JsonRootMissing,

    /// Failed to serialize JSON value to string.
    #[error(transparent)]
    JsonSerialization(#[from] redis_json_api::SerializeError),
}

pub struct DocumentLoader<'env, 'a, F: DocumentFormat> {
    rlookup: &'env mut RLookup<'a>,
    dst_row: &'env mut RLookupRow<'a>,
    ctx: NonNull<ffi::RedisModuleCtx>,
    force_load: bool,
    dmd: &'a DocumentMetadata,
    format: F,
}

/// Format-specific document-loading logic.
///
/// This abstracts away the details of hash vs json documents.
pub trait DocumentFormat {
    /// A handle to a single opened document.
    type Document<'key>: OpenDocument
    where
        Self: 'key;

    /// Open a specific document for per-field loading.
    fn open<'key>(
        &'key self,
        key_name: &'key RedisString,
    ) -> Result<Self::Document<'key>, LoadFieldError>;

    /// Bulk-load all fields at once (HGETALL / JSON root scan).
    ///
    /// This is an alternative to `open` + per-field `load_field`, used when
    /// the caller needs every field (e.g. `FT.SEARCH` with no `RETURN`).
    /// Needs `&mut RLookup` because it may create new keys on the fly.
    fn load_all(
        &self,
        rlookup: &mut RLookup,
        dst_row: &mut RLookupRow,
        key_name: &RedisString,
    ) -> Result<(), LoadAllError>;
}

/// Handle to an opened document. Load individual fields from it.
pub trait OpenDocument {
    fn load_field(&self, kk: &RLookupKey, dst_row: &mut RLookupRow) -> Result<(), LoadFieldError>;
}

impl<'env, 'a, F: DocumentFormat> DocumentLoader<'env, 'a, F> {
    pub const fn new(
        rlookup: &'env mut RLookup<'a>,
        dst_row: &'env mut RLookupRow<'a>,
        ctx: NonNull<ffi::RedisModuleCtx>,
        dmd: &'a DocumentMetadata,
        format: F,
    ) -> Self {
        Self {
            rlookup,
            dst_row,
            ctx,
            force_load: false,
            dmd,
            format,
        }
    }

    pub const fn force_load(mut self, force_load: bool) -> Self {
        self.force_load = force_load;
        self
    }

    pub fn load_all(self) -> Result<(), LoadAllError> {
        // Safety: we know that the ffi::RSSortingVector is the same type as RSSortingVector
        let sorting_vector = unsafe {
            ptr::from_ref(&self.dmd.sortVector)
                .cast::<RSSortingVector>()
                .as_ref()
                .unwrap()
        };
        self.dst_row.set_sorting_vector(Some(sorting_vector));

        self.format.load_all(
            self.rlookup,
            self.dst_row,
            &self.dmd.key_name(Some(self.ctx)),
        )
    }

    /// Load the given `keys` from the document into `dst_row`.
    ///
    /// Mirrors C `loadIndividualKeys`: opens the document lazily on the first
    /// key that actually needs loading. Per-key `is_value_available` (driven by
    /// `force_load`) decides whether each key is fetched or skipped.
    ///
    /// The caller decides which keys to pass — either an explicit list (e.g. a
    /// `LOAD` step's keys) or the lookup's full schema-loadable subset.
    pub fn load_specific<'k, I>(self, keys: I) -> Result<(), LoadFieldError>
    where
        I: IntoIterator,
        I::Item: Deref<Target = RLookupKey<'k>>,
    {
        // SAFETY: `ffi::RSSortingVector` and `RSSortingVector` share a layout.
        let sorting_vector = unsafe {
            ptr::from_ref(&self.dmd.sortVector)
                .cast::<RSSortingVector>()
                .as_ref()
                .unwrap()
        };
        self.dst_row.set_sorting_vector(Some(sorting_vector));

        load_specific_keys(
            &self.format,
            self.dst_row,
            &self.dmd.key_name(Some(self.ctx)),
            keys,
            self.force_load,
        )
    }
}

/// Load specific fields from a document, lazily opening the key handle on first
/// field that actually needs loading.
///
/// Mirrors the C `loadIndividualKeys` pattern: open the key handle once
/// (lazily, on first field that actually needs loading) and reuse it
/// across all field loads. The key is closed when dropped at function end.
pub(crate) fn load_specific_keys<'a, F, I>(
    format: &F,
    dst_row: &mut RLookupRow,
    key_name: &RedisString,
    keys_to_load: I,
    force_load: bool,
) -> Result<(), LoadFieldError>
where
    F: DocumentFormat,
    I: IntoIterator,
    I::Item: std::ops::Deref<Target = RLookupKey<'a>>,
{
    let mut doc = None;
    for key_to_load in keys_to_load {
        let key_to_load = key_to_load.deref();

        if !force_load && is_value_available(key_to_load, dst_row) {
            continue;
        }
        let d = match &doc {
            Some(d) => d,
            None => {
                doc = Some(format.open(key_name)?);
                doc.as_ref().unwrap()
            }
        };
        d.load_field(key_to_load, dst_row)?;
    }
    Ok(())
}

// returns true if the value of the key is already available
// avoids the need to call to redis api to get the value
// i.e. we can use the sorting vector as a cache
fn is_value_available(kk: &RLookupKey, dst_row: &RLookupRow) -> bool {
    // No need to "write" this key. It's always implicitly loaded!
    kk.flags.contains(RLookupKeyFlag::ValAvailable)
        ||
        // The key is marked as being in the sorting vector, but the sorting vector doesnt have it.
        // Skip, because loading from the document won't actually help
        (kk.flags.contains(RLookupKeyFlag::SvSrc) && dst_row.get(kk).is_none())
}
