/*
 * Copyright (c) 2006-Present, Redis Ltd.
 * All rights reserved.
 *
 * Licensed under your choice of the Redis Source Available License 2.0
 * (RSALv2); or (b) the Server Side Public License v1 (SSPLv1); or (c) the
 * GNU Affero General Public License v3 (AGPLv3).
*/

//! C-visible mirrors of [`thin_vec::Header<S>`] for `S = u16` and `S = u64`.
//!
//! Other FFI crates that expose `ThinVec<T, S>` references emit forward
//! declarations of `struct Header_u16` / `struct Header_u64` in their headers.
//! Including `thin_vec.h` provides full definitions so C callers can compute
//! offsets / read the length and capacity directly when needed.

#![allow(non_camel_case_types)]

/// Heap header of a [`thin_vec::ThinVec<T, u16>`].
#[repr(C)]
#[cheadergen::config(export)]
pub struct Header_u16 {
    pub len: u16,
    pub cap: u16,
}

/// Heap header of a [`thin_vec::ThinVec<T, u64>`].
#[repr(C)]
#[cheadergen::config(export)]
pub struct Header_u64 {
    pub len: u64,
    pub cap: u64,
}

// Compile-time guarantees that the FFI mirrors stay binary-compatible with
// the real `thin_vec::Header<S>`. If `thin_vec::Header` changes layout, these
// fail to compile and force this file to be updated in lockstep.
const _: () = {
    assert!(size_of::<Header_u16>() == size_of::<thin_vec::Header<u16>>());
    assert!(align_of::<Header_u16>() == align_of::<thin_vec::Header<u16>>());
    assert!(size_of::<Header_u64>() == size_of::<thin_vec::Header<u64>>());
    assert!(align_of::<Header_u64>() == align_of::<thin_vec::Header<u64>>());
};
