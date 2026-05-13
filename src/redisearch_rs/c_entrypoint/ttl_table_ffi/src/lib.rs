/*
 * Copyright (c) 2006-Present, Redis Ltd.
 * All rights reserved.
 *
 * Licensed under your choice of the Redis Source Available License 2.0
 * (RSALv2); or (b) the Server Side Public License v1 (SSPLv1); or (c) the
 * GNU Affero General Public License v3 (AGPLv3).
*/

//! C-callable bindings for [`ttl_table::TimeToLiveTable`].

use std::{num::NonZeroUsize, ptr, slice};

use ffi::{FieldExpiration, t_docId, t_expirationTimePoint, t_fieldMask};
use field::FieldExpirationPredicate;
use thin_vec::ThinVec;
pub use ttl_table::TimeToLiveTable;

/// Borrowed view of a contiguous run of [`FieldExpiration`] entries.
///
/// The returned pointer aliases storage owned by the table — it is invalidated
/// by any subsequent `_Add` / `_Remove` / `_Destroy` for this table and must
/// not be freed by the caller. A miss is encoded as `ptr == NULL` and
/// `len == 0`.
#[repr(C)]
pub struct FieldExpirationSlice {
    pub ptr: *const FieldExpiration,
    pub len: usize,
}

impl FieldExpirationSlice {
    const EMPTY: Self = Self {
        ptr: ptr::null(),
        len: 0,
    };
}

/// Lazy-initialize a [`TimeToLiveTable`] at `*table`. No-op if `*table` is
/// already non-null. `max_size` is the fixed modulus for the slot formula
/// so it must be ≥ 1.
///
/// # Panics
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
    *slot = Box::into_raw(Box::new(TimeToLiveTable::new(max)));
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
    // SAFETY: `*slot` was obtained from `Box::into_raw` in `_VerifyInit`
    // and has not been freed since.
    drop(unsafe { Box::from_raw(*slot) });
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
    let inner = unsafe { &mut *table };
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
    let inner = unsafe { &mut *table };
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
    unsafe { &*table }.is_empty()
}

/// Borrow the per-field expiration list stored for `doc_id`.
///
/// Returns a [`FieldExpirationSlice`] borrowing storage owned by the table.
/// On miss, both `ptr` and `len` are zero. The returned pointer is invalidated
/// by any subsequent `_Add` / `_Remove` / `_Destroy` for this table and must
/// not be freed by the caller.
///
/// # Safety
///  - `table` must point to a valid, initialized [`TimeToLiveTable`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_GetFieldExpirations(
    table: *const TimeToLiveTable,
    doc_id: t_docId,
) -> FieldExpirationSlice {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    // SAFETY: caller guarantees pointer validity.
    let inner = unsafe { &*table };
    match inner.field_expirations(doc_id) {
        Some(s) => FieldExpirationSlice {
            ptr: s.as_ptr(),
            len: s.len(),
        },
        None => FieldExpirationSlice::EMPTY,
    }
}

/// Single-field expiration check.
///
/// # Returns
/// `true` if the field's state satisfies `predicate` at `expiration_point`,
/// `false` otherwise. Specifically:
/// - With [`FieldExpirationPredicate::Default`], returns `true` iff the
///   field is not expired (untracked fields and documents with no entry are
///   treated as not expired).
/// - With [`FieldExpirationPredicate::Missing`], returns `true` iff the
///   field is expired.
///
/// Documents with no entry trivially satisfy any predicate and return `true`.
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
    let inner = unsafe { &*table };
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
/// # Returns
/// `true` if the set of fields selected by `field_mask` satisfies
/// `predicate` at `expiration_point`:
/// - With [`FieldExpirationPredicate::Default`], returns `true` iff at
///   least one selected field is not expired.
/// - With [`FieldExpirationPredicate::Missing`], returns `true` iff at
///   least one selected field is expired.
///
/// Documents with no entry trivially return `true` under either predicate.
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
    let inner = unsafe { &*table };
    // SAFETY: caller guarantees pointer validity.
    let ep = unsafe { &*expiration_point };
    let len = highest_bit_plus_one(field_mask);
    // SAFETY: caller upholds `build_ft_slice`'s contract (length covers the
    // highest set bit of the mask).
    let ft = unsafe { build_ft_slice(ft_id_to_field_index, len) };
    inner.verify_doc_and_field_mask(doc_id, field_mask, predicate, ep, ft)
}

/// Wide field-mask version of [`TimeToLiveTable_VerifyDocAndFieldMask`].
///
/// # Returns
/// Same semantics as [`TimeToLiveTable_VerifyDocAndFieldMask`] — see that
/// function for the predicate / no-entry cases.
///
/// # Safety
/// Same contract as [`TimeToLiveTable_VerifyDocAndFieldMask`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_VerifyDocAndWideFieldMask(
    table: *const TimeToLiveTable,
    doc_id: t_docId,
    field_mask: t_fieldMask,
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
    let inner = unsafe { &*table };
    // SAFETY: caller guarantees pointer validity.
    let ep = unsafe { &*expiration_point };

    let len = highest_bit_plus_one_wide(field_mask);
    // SAFETY: caller upholds `build_ft_slice`'s contract (length covers the
    // highest set bit of the mask).
    let ft = unsafe { build_ft_slice(ft_id_to_field_index, len) };
    inner.verify_doc_and_wide_field_mask(doc_id, field_mask, predicate, ep, ft)
}

/// Test-only: number of buckets currently allocated.
///
/// Number of buckets currently allocated (lazy-growth high-water mark).
/// Returns 0 if `table` is `NULL`. Exposed for the C `test_cpp_expire`
/// lazy-growth tests.
///
/// # Returns
/// The current bucket-array length, or `0` if `table` is `NULL`.
///
/// # Safety
///  - If non-null, `table` must point to a valid, initialized
///    [`TimeToLiveTable`].
#[unsafe(no_mangle)]
pub const unsafe extern "C" fn TimeToLiveTable_DebugAllocatedBuckets(
    table: *const TimeToLiveTable,
) -> usize {
    if table.is_null() {
        return 0;
    }
    // SAFETY: caller guarantees non-null `table` is initialized.
    unsafe { &*table }.n_allocated_buckets()
}

// =====================================================================
// `ThinVec<FieldExpiration>` C-callable builder helpers
// ---------------------------------------------------------------------
// The C side stores `ThinVec_FieldExpiration` (a single-pointer struct
// generated by cbindgen) in `Document.fieldExpirations`. Zero-initialized
// memory yields `{ .ptr = NULL }`, which is the "uninitialized" sentinel.
// `ThinVec<T>` itself never has a null pointer (it points at a static
// empty-header sentinel when empty), so any read-only / drop-style helper
// must inspect the raw byte pattern before constructing a Rust reference.
//
// Lifecycle expected of C callers:
//  1. zero-init the slot (rm_calloc / `{ .ptr = NULL }`)
//  2. before the first `_push`, call `_new()` or `_with_capacity()`
//     to install a real (sentinel) `ThinVec`
//  3. transfer ownership to the table via `TimeToLiveTable_Add`, then
//     reset the slot to `{ .ptr = NULL }`
//  4. or, on the abort path, call `_free()` to drop the ThinVec; this
//     also resets the slot back to the NULL sentinel so it can be safely
//     freed twice.
// =====================================================================

/// Returns whether the C-facing slot is the NULL-pointer "uninit" sentinel.
///
/// `ThinVec<T>` is exactly one pointer in memory; the cbindgen output
/// describes it as `{ Header_u64* ptr; }`. A zero-initialized C struct
/// (`{ .ptr = NULL }`) does not correspond to any valid Rust `ThinVec`, so we
/// must read the raw byte pattern before going through `&ThinVec`.
///
/// # Safety
///
/// `v` must point to a readable single-pointer-sized slot. It may legally
/// contain a NULL pointer (uninit sentinel) or a valid `ThinVec<T>` value.
#[inline]
const unsafe fn slot_ptr_is_null(v: *const ThinVec<FieldExpiration>) -> bool {
    let raw = v.cast::<*const u8>();
    // SAFETY: caller guarantees `v` points to a pointer-sized readable slot.
    unsafe { (*raw).is_null() }
}

/// Construct an empty `ThinVec<FieldExpiration>`. The returned value points
/// at a shared static empty-header sentinel and performs no heap allocation.
#[unsafe(no_mangle)]
pub const extern "C" fn ThinVec_FieldExpiration_new() -> ThinVec<FieldExpiration> {
    ThinVec::new()
}

/// Construct a `ThinVec<FieldExpiration>` pre-sized for `cap` elements.
/// A `cap` of `0` is equivalent to `_new()` (returns the empty sentinel,
/// no allocation).
#[unsafe(no_mangle)]
pub extern "C" fn ThinVec_FieldExpiration_with_capacity(cap: usize) -> ThinVec<FieldExpiration> {
    ThinVec::with_capacity(cap)
}

/// Append `fe` to the `ThinVec` at `*v`, growing the allocation as needed.
///
/// # Safety
///  - `v` must point to a *fully initialized* `ThinVec<FieldExpiration>`
///    obtained from `ThinVec_FieldExpiration_new` or
///    `ThinVec_FieldExpiration_with_capacity`. Calling `_push` on a slot
///    that is still in the NULL uninit-sentinel state is undefined.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ThinVec_FieldExpiration_push(
    v: *mut ThinVec<FieldExpiration>,
    fe: FieldExpiration,
) {
    debug_assert!(!v.is_null(), "v cannot be NULL");
    debug_assert!(
        // SAFETY: `v` non-null and pointer-sized readable per caller contract.
        !unsafe { slot_ptr_is_null(v) },
        "ThinVec slot must be initialized via _new() / _with_capacity() before _push()"
    );
    // SAFETY: caller guarantees `v` points to a valid, exclusively borrowed
    // `ThinVec<FieldExpiration>`.
    let inner = unsafe { &mut *v };
    inner.push(fe);
}

/// Returns the number of elements currently stored at `*v`.
///
/// Tolerates the NULL-pointer uninit sentinel — returns 0 in that case.
///
/// # Safety
///  - `v` must point to a readable pointer-sized slot containing either the
///    uninit sentinel (`{ .ptr = NULL }`) or a valid
///    `ThinVec<FieldExpiration>`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ThinVec_FieldExpiration_len(v: *const ThinVec<FieldExpiration>) -> usize {
    debug_assert!(!v.is_null(), "v cannot be NULL");
    // SAFETY: caller guarantees `v` is a readable pointer-sized slot.
    if unsafe { slot_ptr_is_null(v) } {
        return 0;
    }
    // SAFETY: non-null sentinel means the slot holds a valid `ThinVec`.
    unsafe { &*v }.len()
}

/// Returns a pointer to the contiguous element storage at `*v`.
///
/// Tolerates the NULL-pointer uninit sentinel — returns `NULL` in that case.
/// The returned pointer aliases the `ThinVec`'s buffer and is invalidated by
/// any subsequent push / free / ownership transfer.
///
/// # Safety
///  - `v` must point to a readable pointer-sized slot containing either the
///    uninit sentinel or a valid `ThinVec<FieldExpiration>`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ThinVec_FieldExpiration_as_ptr(
    v: *const ThinVec<FieldExpiration>,
) -> *const FieldExpiration {
    debug_assert!(!v.is_null(), "v cannot be NULL");
    // SAFETY: caller guarantees `v` is a readable pointer-sized slot.
    if unsafe { slot_ptr_is_null(v) } {
        return ptr::null();
    }
    // SAFETY: non-null sentinel means the slot holds a valid `ThinVec`.
    unsafe { &*v }.as_ptr()
}

/// Drop the `ThinVec` at `*v` and reset the slot to the NULL uninit
/// sentinel. Safe to call on an already-NULL slot (no-op) and therefore
/// safe to call twice in a row.
///
/// # Safety
///  - `v` must point to a writable pointer-sized slot containing either the
///    uninit sentinel or a valid `ThinVec<FieldExpiration>` with no live
///    aliases.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ThinVec_FieldExpiration_free(v: *mut ThinVec<FieldExpiration>) {
    debug_assert!(!v.is_null(), "v cannot be NULL");
    // SAFETY: caller guarantees `v` is a readable pointer-sized slot.
    if unsafe { slot_ptr_is_null(v) } {
        return;
    }
    // SAFETY: take ownership by reading the value out; the slot is then
    // overwritten with the NULL sentinel to prevent a double-free if the
    // caller calls us again.
    let owned = unsafe { ptr::read(v) };
    drop(owned);
    let raw = v.cast::<*mut u8>();
    // SAFETY: same single-pointer slot, written as a NULL pointer.
    unsafe { *raw = ptr::null_mut() };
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
const fn highest_bit_plus_one_wide(mask: t_fieldMask) -> usize {
    if mask == 0 {
        0
    } else if size_of::<t_fieldMask>() == size_of::<u128>() {
        (u128::BITS - mask.leading_zeros()) as usize
    } else {
        (u64::BITS - mask.leading_zeros()) as usize
    }
}

/// Build the borrowed `ft_id_to_field_index` slice the underlying methods
/// expect. The pointer may be `NULL` only when `len == 0`.
///
/// # Safety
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
