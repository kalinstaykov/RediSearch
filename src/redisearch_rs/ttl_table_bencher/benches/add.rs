/*
 * Copyright (c) 2006-Present, Redis Ltd.
 * All rights reserved.
 *
 * Licensed under your choice of the Redis Source Available License 2.0
 * (RSALv2); or (b) the Server Side Public License v1 (SSPLv1); or (c) the
 * GNU Affero General Public License v3 (AGPLv3).
*/

//! Bulk-insert benchmarks for `TimeToLiveTable::add`.

use std::{hint::black_box, num::NonZeroUsize};

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use ttl_table::TimeToLiveTable;
use ttl_table_bencher::{DocsInput, FieldExpirationInput, create_docs};

/// Sweep `N` along the production-relevant scale for sequential doc IDs.
/// `max_size` matches `N` to keep the load factor at 1.0 (saturated table).
fn add_sequential(c: &mut Criterion) {
    let mut group = c.benchmark_group("add/sequential");

    let doc_inputs = [
        // 1k, filled at 100%
        DocsInput {
            count: 1_000,
            start_doc_id_from: 0,
            fill_probability: 1.0,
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
        // 100k, filled at 100%
        DocsInput {
            count: 100_000,
            start_doc_id_from: 0,
            fill_probability: 1.0,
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
        // 1M, filled at 100%
        DocsInput {
            count: 1_000_000,
            start_doc_id_from: 0,
            fill_probability: 1.0,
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
    ];

    for max_size in [1_000, 100_000, 1_000_000] {
        let max_size = NonZeroUsize::new(max_size as usize).unwrap();

        for doc_input in &doc_inputs {

            group.throughput(Throughput::Elements(doc_input.count as u64));
            group.bench_function(BenchmarkId::from_parameter(format!("slot size: {}; pop count: {}; filled at: {}", max_size, doc_input.count, doc_input.fill_probability)), |b| {
                b.iter_batched(
                    || {
                        create_docs(*doc_input, rand::rng())
                    },
                    |inputs| {
                        let mut t = TimeToLiveTable::new(max_size);
                        for (doc_id, fields) in inputs {
                            unsafe { black_box(t.add(black_box(doc_id), black_box(fields))) };
                        }
                        t
                    },
                    BatchSize::LargeInput,
                )
            });
        }
    }

    group.finish();
}

criterion_group!(benches, add_sequential);
criterion_main!(benches);
