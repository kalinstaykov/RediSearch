/*
 * Copyright (c) 2006-Present, Redis Ltd.
 * All rights reserved.
 *
 * Licensed under your choice of the Redis Source Available License 2.0
 * (RSALv2); or (b) the Server Side Public License v1 (SSPLv1); or (c) the
 * GNU Affero General Public License v3 (AGPLv3).
*/

//! C-callable bindings for [`ttl_table::TimeToLiveTable`].

#![allow(non_camel_case_types, non_snake_case)]

use std::{marker::PhantomData, num::NonZeroUsize, ptr, slice};

use ffi::{FieldExpiration, FieldMask, t_docId, t_expirationTimePoint};
use field::FieldExpirationPredicate;
use thin_vec::ThinVec;

/// Opaque, heap-allocated handle to a [`ttl_table::TimeToLiveTable`].
///
/// From C this is an opaque struct pointer; from Rust the inner table is
/// reached through pointer casts.
pub struct TimeToLiveTable {
    _marker: PhantomData<ttl_table::TimeToLiveTable>,
}

/// Convert the argument to `&'a ttl_table::TimeToLiveTable`
///
/// # Safety
///
/// The caller guarantees `table` points to an initialized
/// `ttl_table::TimeToLiveTable` allocated by `_VerifyInit`.
#[inline]
const unsafe fn as_inner<'a>(table: *const TimeToLiveTable) -> &'a ttl_table::TimeToLiveTable {
    // SAFETY: caller guarantees it
    unsafe { &*table.cast::<ttl_table::TimeToLiveTable>() }
}

/// Convert the argument to `&'a mut ttl_table::TimeToLiveTable`
///
/// # Safety
///
/// The caller guarantees `table` points to an initialized
/// `ttl_table::TimeToLiveTable` allocated by `_VerifyInit` and that no
/// other reference to it exists for the duration of `'a`.
#[inline]
const unsafe fn as_inner_mut<'a>(
    table: *mut TimeToLiveTable,
) -> &'a mut ttl_table::TimeToLiveTable {
    // SAFETY: caller guarantees it
    unsafe { &mut *table.cast::<ttl_table::TimeToLiveTable>() }
}

/// Lazy-initialise a [`TimeToLiveTable`] at `*table`. No-op if `*table` is
/// already non-null. `max_size` is the fixed modulus for the slot formula
/// so it must be ≥ 1.
///
/// # Panic
/// `max_size` must be ≥ 1, otherwise the function panics
///
/// # Safety
///  - `table` must be a valid, writable `*mut *mut TimeToLiveTable`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_VerifyInit(
    table: *mut *mut TimeToLiveTable,
    max_size: usize,
) {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    // SAFETY: caller guarantees `table` is a valid writable pointer.
    let slot = unsafe { &mut *table };
    if !slot.is_null() {
        return;
    }
    let max = NonZeroUsize::new(max_size).expect("TTL table maxSize must be >= 1");
    let inner = Box::new(ttl_table::TimeToLiveTable::new(max));
    *slot = Box::into_raw(inner).cast::<TimeToLiveTable>();
}

/// Destroy the [`TimeToLiveTable`] at `*table` and write `NULL` back to it.
/// No-op if `*table` is already null.
///
/// # Safety
///  - `table` must be a valid, writable `*mut *mut TimeToLiveTable`.
///  - If `*table` is non-null, it must point to a value previously returned
///    by [`TimeToLiveTable_VerifyInit`] and not yet destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_Destroy(table: *mut *mut TimeToLiveTable) {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    // SAFETY: caller guarantees `table` is a valid writable pointer.
    let slot = unsafe { &mut *table };
    if slot.is_null() {
        return;
    }
    let inner_ptr = slot.cast::<ttl_table::TimeToLiveTable>();
    // SAFETY: `inner_ptr` was obtained from `Box::into_raw` in
    // `_VerifyInit` and has not been freed since.
    drop(unsafe { Box::from_raw(inner_ptr) });
    *slot = ptr::null_mut();
}

/// Insert a document's per-field expirations. Ownership of `sorted_by_id`
/// transfers to the table.
///
/// # Safety
///  - `table` must point to a valid, initialized [`TimeToLiveTable`] (no
///    other reference to it must exist for the duration of the call).
///  - `sorted_by_id` must be non-empty and sorted ascending by `index`.
///  - `doc_id` must not already be present in the table.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_Add(
    table: *mut TimeToLiveTable,
    doc_id: t_docId,
    sorted_by_id: ThinVec<FieldExpiration>,
) {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    // SAFETY: caller guarantees pointer validity and exclusive access.
    let inner = unsafe { as_inner_mut(table) };
    // SAFETY: caller upholds `add`'s preconditions (documented above).
    unsafe { inner.add(doc_id, sorted_by_id) };
}

/// Remove the entry for `doc_id`, if any. No-op if absent.
///
/// # Safety
///  - `table` must point to a valid, initialized [`TimeToLiveTable`] with
///    no other live references.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_Remove(table: *mut TimeToLiveTable, doc_id: t_docId) {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    // SAFETY: caller guarantees pointer validity and exclusive access.
    let inner = unsafe { as_inner_mut(table) };
    let _ = inner.remove(doc_id);
}

/// Returns whether the table holds no entries.
///
/// # Safety
///  - `table` must point to a valid, initialized [`TimeToLiveTable`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_IsEmpty(table: *const TimeToLiveTable) -> bool {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    // SAFETY: caller guarantees pointer validity.
    unsafe { as_inner(table) }.is_empty()
}

/// Borrow the per-field expiration list stored for `doc_id`.
///
/// On hit returns a non-null pointer and writes the slice length to
/// `*out_len`. On miss returns `NULL` and writes `0`. The returned pointer
/// aliases storage owned by the table — it is invalidated by any subsequent
/// `_Add` / `_Remove` / `_Destroy` for this table and must not be freed by
/// the caller.
///
/// # Safety
///  - `table` must point to a valid, initialized [`TimeToLiveTable`].
///  - `out_len` must be a valid, writable `*mut size_t`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_GetFieldExpirations(
    table: *const TimeToLiveTable,
    doc_id: t_docId,
    out_len: *mut usize,
) -> *const FieldExpiration {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    debug_assert!(!out_len.is_null(), "out_len cannot be NULL");
    // SAFETY: caller guarantees pointer validity.
    let inner = unsafe { as_inner(table) };
    match inner.field_expirations(doc_id) {
        Some(s) => {
            // SAFETY: `out_len` validity asserted by caller.
            unsafe { *out_len = s.len() };
            s.as_ptr()
        }
        None => {
            // SAFETY: same as above.
            unsafe { *out_len = 0 };
            ptr::null()
        }
    }
}

/// Single-field expiration check.
///
/// # Safety
///  - `table` must point to a valid, initialized [`TimeToLiveTable`].
///  - `expiration_point` must be a valid `*const t_expirationTimePoint`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_VerifyDocAndField(
    table: *const TimeToLiveTable,
    doc_id: t_docId,
    field_index: u16,
    predicate: FieldExpirationPredicate,
    expiration_point: *const t_expirationTimePoint,
) -> bool {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    debug_assert!(
        !expiration_point.is_null(),
        "expiration_point cannot be NULL"
    );
    // SAFETY: caller guarantees pointer validity.
    let inner = unsafe { as_inner(table) };
    // SAFETY: caller guarantees pointer validity.
    let ep = unsafe { &*expiration_point };
    inner.verify_doc_and_field(doc_id, field_index, predicate, ep)
}

/// 32-bit field-mask expiration check.
///
/// `ft_id_to_field_index` must point to at least
/// `highest_set_bit(field_mask) + 1` valid `u16` entries.
/// May be `NULL` when `field_mask == 0`.
///
/// # Safety
///  - `table` must point to a valid, initialized [`TimeToLiveTable`].
///  - `expiration_point` must be a valid `*const t_expirationTimePoint`.
///  - `ft_id_to_field_index` must satisfy the bound above.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_VerifyDocAndFieldMask(
    table: *const TimeToLiveTable,
    doc_id: t_docId,
    field_mask: u32,
    predicate: FieldExpirationPredicate,
    expiration_point: *const t_expirationTimePoint,
    ft_id_to_field_index: *const u16,
) -> bool {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    debug_assert!(
        !expiration_point.is_null(),
        "expiration_point cannot be NULL"
    );
    // SAFETY: caller guarantees pointer validity.
    let inner = unsafe { as_inner(table) };
    // SAFETY: caller guarantees pointer validity.
    let ep = unsafe { &*expiration_point };
    let len = highest_bit_plus_one(field_mask);
    // SAFETY: caller upholds `build_ft_slice`'s contract (length covers the
    // highest set bit of the mask).
    let ft = unsafe { build_ft_slice(ft_id_to_field_index, len) };
    inner.verify_doc_and_field_mask(doc_id, field_mask, predicate, ep, ft)
}

/// Wide field-mask expiration check, accepting whichever width the C
/// `t_fieldMask` typedef resolves to (`__uint128_t` on 64-bit, `uint64_t`
/// on `RS_NO_U128` / 32-bit). Internally dispatches to the matching
/// `verify_mask` implementation based on `size_of::<FieldMask>()`.
///
/// # Safety
/// Same contract as [`TimeToLiveTable_VerifyDocAndFieldMask`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_VerifyDocAndWideFieldMask(
    table: *const TimeToLiveTable,
    doc_id: t_docId,
    field_mask: FieldMask,
    predicate: FieldExpirationPredicate,
    expiration_point: *const t_expirationTimePoint,
    ft_id_to_field_index: *const u16,
) -> bool {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    debug_assert!(
        !expiration_point.is_null(),
        "expiration_point cannot be NULL"
    );
    // SAFETY: caller guarantees pointer validity.
    let inner = unsafe { as_inner(table) };
    // SAFETY: caller guarantees pointer validity.
    let ep = unsafe { &*expiration_point };

    let len = highest_bit_plus_one_wide(field_mask);
    // SAFETY: same as the `u64` arm.
    let ft = unsafe { build_ft_slice(ft_id_to_field_index, len) };
    inner.verify_doc_and_wide_field_mask(doc_id, field_mask, predicate, ep, ft)
}

/// Test-only: number of buckets currently allocated. Returns 0 if `table`
/// is `NULL`.
///
/// # Safety
///  - If non-null, `table` must point to a valid, initialized
///    [`TimeToLiveTable`].
#[cfg(feature = "test-utils")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_DebugAllocatedBuckets(
    table: *const TimeToLiveTable,
) -> usize {
    if table.is_null() {
        return 0;
    }
    // SAFETY: caller guarantees non-null `table` is initialized.
    unsafe { as_inner(table) }.n_allocated_buckets()
}

#[inline]
const fn highest_bit_plus_one(mask: u32) -> usize {
    if mask == 0 {
        0
    } else {
        (u32::BITS - mask.leading_zeros()) as usize
    }
}

#[inline]
const fn highest_bit_plus_one_wide(mask: FieldMask) -> usize {
    if mask == 0 {
        0
    } else if size_of::<FieldMask>() == size_of::<u128>() {
        (u128::BITS - mask.leading_zeros()) as usize
    } else {
        (u64::BITS - mask.leading_zeros()) as usize
    }
}

/// Build the borrowed `ft_id_to_field_index` slice the underlying methods
/// expect. The pointer may be `NULL` only when `len == 0`.
///
/// # Safety
///
/// The caller guarantees `ptr` covers at least `len` valid `u16`
/// entries.
#[inline]
unsafe fn build_ft_slice<'a>(ptr: *const u16, len: usize) -> &'a [u16] {
    if len == 0 {
        &[]
    } else {
        debug_assert!(
            !ptr.is_null(),
            "ft_id_to_field_index cannot be NULL when field_mask != 0"
        );
        // SAFETY: the caller guarantees it
        unsafe { slice::from_raw_parts(ptr, len) }
    }
}
