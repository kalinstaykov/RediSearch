/*
 * Copyright (c) 2006-Present, Redis Ltd.
 * All rights reserved.
 *
 * Licensed under your choice of the Redis Source Available License 2.0
 * (RSALv2); or (b) the Server Side Public License v1 (SSPLv1); or (c) the
 * GNU Affero General Public License v3 (AGPLv3).
*/

//! C-callable bindings for [`ttl_table::TimeToLiveTable`].

use std::{ffi::c_void, num::NonZeroUsize, ptr, slice};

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

/// Opaque C handle for a [`ThinVec<FieldExpiration>`].
///
/// The C side treats this as a single-pointer struct; the actual `ThinVec`
/// layout is hidden behind an opaque `void *ptr`. Construction, mutation, and
/// drop happen exclusively via the `ThinVec_FieldExpiration_*` helpers below.
///
/// A zero-initialized handle (`{ .ptr = NULL }`) is the "uninit" sentinel and
/// is *not* a valid `ThinVec`. The `slot_ptr_is_null` check below inspects the
/// raw byte pattern before any conversion to `ThinVec<FieldExpiration>`.
#[repr(C)]
#[cheadergen::config(export)]
pub struct ThinVec_FieldExpiration {
    pub ptr: *mut c_void,
}

// Compile-time guarantees that the opaque wrapper stays binary-compatible with
// `ThinVec<FieldExpiration>`. If `thin_vec::ThinVec` changes layout these will
// fail to compile and force this file to be updated in lockstep.
const _: () = {
    assert!(
        size_of::<ThinVec_FieldExpiration>() == size_of::<ThinVec<FieldExpiration>>(),
        "ThinVec_FieldExpiration must be the same size as ThinVec<FieldExpiration>"
    );
    assert!(
        align_of::<ThinVec_FieldExpiration>() == align_of::<ThinVec<FieldExpiration>>(),
        "ThinVec_FieldExpiration must have the same alignment as ThinVec<FieldExpiration>"
    );
};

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
///  - `sorted_by_id` must be a valid handle previously produced by
///    [`ThinVec_FieldExpiration_new`] or
///    [`ThinVec_FieldExpiration_with_capacity`] (i.e. not the NULL uninit
///    sentinel), must be non-empty, and its entries must be sorted ascending
///    by `index`.
///  - `doc_id` must not already be present in the table.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimeToLiveTable_Add(
    table: *mut TimeToLiveTable,
    doc_id: t_docId,
    sorted_by_id: ThinVec_FieldExpiration,
) {
    debug_assert!(!table.is_null(), "table cannot be NULL");
    // SAFETY: caller guarantees pointer validity and exclusive access.
    let inner = unsafe { &mut *table };
    // SAFETY: `ThinVec_FieldExpiration` is a `#[repr(C)]` single-pointer
    // wrapper with the same size/align as `ThinVec<FieldExpiration>` (verified
    // at compile time). The caller passed ownership of a valid handle, so the
    // bit pattern is a fully-initialized `ThinVec<FieldExpiration>`.
    let sorted_by_id: ThinVec<FieldExpiration> =
        unsafe { core::mem::transmute(sorted_by_id) };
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
// `ThinVec_FieldExpiration` C-callable builder helpers
// ---------------------------------------------------------------------
// The C side stores `ThinVec_FieldExpiration` (a single-pointer opaque
// struct defined above) in `Document.fieldExpirations`. Zero-initialized
// memory yields `{ .ptr = NULL }`, which is the "uninitialized" sentinel.
// A real `ThinVec<T>` never has a null pointer (it points at a static
// empty-header sentinel when empty), so any read-only / drop-style helper
// must inspect the raw byte pattern before transmuting the slot into a
// Rust `ThinVec` reference.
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
/// `ThinVec_FieldExpiration` is exactly one pointer in memory. A
/// zero-initialized C struct (`{ .ptr = NULL }`) does not correspond to any
/// valid Rust `ThinVec`, so we must read the raw byte pattern before going
/// through `&ThinVec`.
///
/// # Safety
///
/// `v` must point to a readable single-pointer-sized slot. It may legally
/// contain a NULL pointer (uninit sentinel) or a valid
/// `ThinVec<FieldExpiration>` bit pattern.
#[inline]
const unsafe fn slot_ptr_is_null(v: *const ThinVec_FieldExpiration) -> bool {
    let raw = v.cast::<*const u8>();
    // SAFETY: caller guarantees `v` points to a pointer-sized readable slot.
    unsafe { (*raw).is_null() }
}

/// Construct an empty `ThinVec<FieldExpiration>`. The returned value points
/// at a shared static empty-header sentinel and performs no heap allocation.
#[unsafe(no_mangle)]
pub const extern "C" fn ThinVec_FieldExpiration_new() -> ThinVec_FieldExpiration {
    // SAFETY: size/align of `ThinVec_FieldExpiration` match those of
    // `ThinVec<FieldExpiration>` (verified at compile time above).
    unsafe { core::mem::transmute(ThinVec::<FieldExpiration>::new()) }
}

/// Construct a `ThinVec<FieldExpiration>` pre-sized for `cap` elements.
/// A `cap` of `0` is equivalent to `_new()` (returns the empty sentinel,
/// no allocation).
#[unsafe(no_mangle)]
pub extern "C" fn ThinVec_FieldExpiration_with_capacity(cap: usize) -> ThinVec_FieldExpiration {
    // SAFETY: size/align of `ThinVec_FieldExpiration` match those of
    // `ThinVec<FieldExpiration>` (verified at compile time above).
    unsafe { core::mem::transmute(ThinVec::<FieldExpiration>::with_capacity(cap)) }
}

/// Append `fe` to the `ThinVec` at `*v`, growing the allocation as needed.
///
/// # Safety
///  - `v` must point to a *fully initialized* `ThinVec_FieldExpiration`
///    obtained from `ThinVec_FieldExpiration_new` or
///    `ThinVec_FieldExpiration_with_capacity`. Calling `_push` on a slot
///    that is still in the NULL uninit-sentinel state is undefined.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ThinVec_FieldExpiration_push(
    v: *mut ThinVec_FieldExpiration,
    fe: FieldExpiration,
) {
    debug_assert!(!v.is_null(), "v cannot be NULL");
    debug_assert!(
        // SAFETY: `v` non-null and pointer-sized readable per caller contract.
        !unsafe { slot_ptr_is_null(v) },
        "ThinVec slot must be initialized via _new() / _with_capacity() before _push()"
    );
    // SAFETY: the wrapper has the same layout as `ThinVec<FieldExpiration>`
    // (size/align asserts above) and the NULL check above proved the bit
    // pattern is a valid `ThinVec`. Caller guarantees exclusive access.
    let inner = unsafe { &mut *v.cast::<ThinVec<FieldExpiration>>() };
    inner.push(fe);
}

/// Returns the number of elements currently stored at `*v`.
///
/// Tolerates the NULL-pointer uninit sentinel — returns 0 in that case.
///
/// # Safety
///  - `v` must point to a readable pointer-sized slot containing either the
///    uninit sentinel (`{ .ptr = NULL }`) or a valid
///    `ThinVec_FieldExpiration`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ThinVec_FieldExpiration_len(v: *const ThinVec_FieldExpiration) -> usize {
    debug_assert!(!v.is_null(), "v cannot be NULL");
    // SAFETY: caller guarantees `v` is a readable pointer-sized slot.
    if unsafe { slot_ptr_is_null(v) } {
        return 0;
    }
    // SAFETY: non-null sentinel + matching layout means the slot holds a
    // valid `ThinVec<FieldExpiration>`.
    unsafe { &*v.cast::<ThinVec<FieldExpiration>>() }.len()
}

/// Returns a pointer to the contiguous element storage at `*v`.
///
/// Tolerates the NULL-pointer uninit sentinel — returns `NULL` in that case.
/// The returned pointer aliases the `ThinVec`'s buffer and is invalidated by
/// any subsequent push / free / ownership transfer.
///
/// # Safety
///  - `v` must point to a readable pointer-sized slot containing either the
///    uninit sentinel or a valid `ThinVec_FieldExpiration`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ThinVec_FieldExpiration_as_ptr(
    v: *const ThinVec_FieldExpiration,
) -> *const FieldExpiration {
    debug_assert!(!v.is_null(), "v cannot be NULL");
    // SAFETY: caller guarantees `v` is a readable pointer-sized slot.
    if unsafe { slot_ptr_is_null(v) } {
        return ptr::null();
    }
    // SAFETY: non-null sentinel + matching layout means the slot holds a
    // valid `ThinVec<FieldExpiration>`.
    unsafe { &*v.cast::<ThinVec<FieldExpiration>>() }.as_ptr()
}

/// Drop the `ThinVec` at `*v` and reset the slot to the NULL uninit
/// sentinel. Safe to call on an already-NULL slot (no-op) and therefore
/// safe to call twice in a row.
///
/// # Safety
///  - `v` must point to a writable pointer-sized slot containing either the
///    uninit sentinel or a valid `ThinVec_FieldExpiration` with no live
///    aliases.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ThinVec_FieldExpiration_free(v: *mut ThinVec_FieldExpiration) {
    debug_assert!(!v.is_null(), "v cannot be NULL");
    // SAFETY: caller guarantees `v` is a readable pointer-sized slot.
    if unsafe { slot_ptr_is_null(v) } {
        return;
    }
    // SAFETY: take ownership by reading the value out as the underlying
    // `ThinVec<FieldExpiration>` (matching layout asserted above); the slot
    // is then overwritten with the NULL sentinel to prevent a double-free if
    // the caller calls us again.
    let owned = unsafe { ptr::read(v.cast::<ThinVec<FieldExpiration>>()) };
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
