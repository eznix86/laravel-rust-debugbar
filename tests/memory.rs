#[allow(dead_code)]
mod common;

use std::alloc::System;

use common::*;
use laravel_rust_debugbar::CountingAllocator;

#[global_allocator]
static ALLOCATOR: CountingAllocator<System> = CountingAllocator::new(System);

#[laravel::test]
async fn a_request_records_the_peak_of_its_own_allocations() {
    let app = configure().with_envs([("DEBUGBAR_BACKTRACE", "false")]).create();

    let large = record_of(&app, "/allocate").await;
    let small = record_of(&app, "/data").await;

    let large = large["memory_request_peak_bytes"].as_u64().unwrap();
    let small = small["memory_request_peak_bytes"].as_u64().unwrap();
    assert!(large >= 8 * 1024 * 1024, "{large}");
    assert!(small < 8 * 1024 * 1024, "{small}");
}
