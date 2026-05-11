/*
 * Copyright (c) 2006-Present, Redis Ltd.
 * All rights reserved.
 *
 * Licensed under your choice of the Redis Source Available License 2.0
 * (RSALv2); or (b) the Server Side Public License v1 (SSPLv1); or (c) the
 * GNU Affero General Public License v3 (AGPLv3).
*/

//! Read-side benchmarks for `TimeToLiveTable::verify_doc_and_field`.

use std::hint::black_box;
use std::num::NonZeroUsize;

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use ffi::t_docId;
use ttl_table::{FieldExpirationPredicate, test_utils::NOW};
use ttl_table_bencher::{DocsInput, FieldExpirationInput, create_and_populate, create_docs};

/// Sweep `verify_doc_and_field` over the same `(max_size, count, fill_probability)`
/// matrix as `add.rs`, querying doc_ids that are guaranteed not to be in the table.
fn verify_doc_and_field_doc_default(c: &mut Criterion) {
    let mut group = c.benchmark_group("verify_doc_and_field/doc_default");

    let doc_inputs = [
        // 1k, filled at 90%
        DocsInput {
            count: 1_000,
            start_doc_id_from: 0,
            fill_probability: 0.9,
            field_expiration_input: FieldExpirationInput {
                count_mean: 5,
                count_variation: 2,
                fill_probability: 1.0,
                expired_percentage: 0.,
                far_future_percentage: 0.
            }
        },
        // 1k, filled at 50%
        DocsInput {
            count: 1_000,
            start_doc_id_from: 0,
            fill_probability: 0.5,
            field_expiration_input: FieldExpirationInput {
                count_mean: 5,
                count_variation: 2,
                fill_probability: 1.0,
                expired_percentage: 0.,
                far_future_percentage: 0.
            }
        },
        // 1k, filled at 10%
        DocsInput {
            count: 1_000,
            start_doc_id_from: 0,
            fill_probability: 0.1,
            field_expiration_input: FieldExpirationInput {
                count_mean: 5,
                count_variation: 2,
                fill_probability: 1.0,
                expired_percentage: 0.,
                far_future_percentage: 0.
            }
        },
        // 100k, filled at 90%
        DocsInput {
            count: 100_000,
            start_doc_id_from: 0,
            fill_probability: 0.9,
            field_expiration_input: FieldExpirationInput {
                count_mean: 5,
                count_variation: 2,
                fill_probability: 1.0,
                expired_percentage: 0.,
                far_future_percentage: 0.
            }
        },
        // 100k, filled at 50%
        DocsInput {
            count: 100_000,
            start_doc_id_from: 0,
            fill_probability: 0.5,
            field_expiration_input: FieldExpirationInput {
                count_mean: 5,
                count_variation: 2,
                fill_probability: 1.0,
                expired_percentage: 0.,
                far_future_percentage: 0.
            }
        },
        // 100k, filled at 10%
        DocsInput {
            count: 100_000,
            start_doc_id_from: 0,
            fill_probability: 0.1,
            field_expiration_input: FieldExpirationInput {
                count_mean: 5,
                count_variation: 2,
                fill_probability: 1.0,
                expired_percentage: 0.,
                far_future_percentage: 0.
            }
        },
        // 1M, filled at 90%
        DocsInput {
            count: 1_000_000,
            start_doc_id_from: 0,
            fill_probability: 0.9,
            field_expiration_input: FieldExpirationInput {
                count_mean: 5,
                count_variation: 2,
                fill_probability: 1.0,
                expired_percentage: 0.,
                far_future_percentage: 0.
            }
        },
        // 1M, filled at 50%
        DocsInput {
            count: 1_000_000,
            start_doc_id_from: 0,
            fill_probability: 0.5,
            field_expiration_input: FieldExpirationInput {
                count_mean: 5,
                count_variation: 2,
                fill_probability: 1.0,
                expired_percentage: 0.,
                far_future_percentage: 0.
            }
        },
        // 1M, filled at 10%
        DocsInput {
            count: 1_000_000,
            start_doc_id_from: 0,
            fill_probability: 0.1,
            field_expiration_input: FieldExpirationInput {
                count_mean: 5,
                count_variation: 2,
                fill_probability: 1.0,
                expired_percentage: 0.,
                far_future_percentage: 0.
            }
        },
    ];

    for max_size in [1_000, 100_000, 1_000_000] {
        let max_size = NonZeroUsize::new(max_size as usize).unwrap();

        for doc_input in &doc_inputs {
            let inputs = create_docs(*doc_input, rand::rng());
            // SAFETY: `create_docs` returns FieldExpiration vectors sorted by `index`
            // (constructed monotonically in `0..real_count`), satisfying `add`'s precondition.
            let table = unsafe { create_and_populate(max_size, inputs) };

            group.throughput(Throughput::Elements(1));
            group.bench_function(BenchmarkId::from_parameter(format!("slot size: {}; pop count: {}; filled at: {}", max_size, doc_input.count, doc_input.fill_probability)), |b| {
                b.iter_batched(|| {
                    (0..doc_input.count).collect::<Vec<_>>()
                },
                    |doc_ids| {
                    for doc_id in doc_ids {
                        black_box(table.verify_doc_and_field(
                            black_box(doc_id as t_docId),
                            0,
                            FieldExpirationPredicate::Default,
                            &NOW,
                        ));
                    }
                }, BatchSize::LargeInput);
            });
        }
    }

    group.finish();
}

criterion_group!(benches, verify_doc_and_field_doc_default);
criterion_main!(benches);
