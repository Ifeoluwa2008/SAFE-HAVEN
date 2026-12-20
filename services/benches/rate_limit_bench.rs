//! Backend benchmarking suite (issue #1111): rate-limiter throughput.
//!
//! ```bash
//! cargo bench -p safe-haven-backend --bench rate_limit_bench
//! ```
//!
//! Prints operations/second for the hot paths the DDoS middleware runs on
//! every request. Exits non-zero if throughput falls below a conservative
//! floor, so CI can catch order-of-magnitude regressions.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Instant;

use safe_haven_backend::config::{
    BehavioralLimitConfig, DdosMitigationConfig, GracefulDegradationConfig, IpRateLimitConfig,
};
use safe_haven_backend::rate_limit::RateLimiter;

const MIN_OPS_PER_SEC: f64 = 10_000.0;

fn limiter() -> RateLimiter {
    RateLimiter::new(
        IpRateLimitConfig::default(),
        BehavioralLimitConfig::default(),
        DdosMitigationConfig::default(),
        GracefulDegradationConfig::default(),
    )
}

fn bench<F: FnMut()>(name: &str, iterations: u32, mut run: F) -> bool {
    let started = Instant::now();
    for _ in 0..iterations {
        run();
    }
    let elapsed = started.elapsed().as_secs_f64();
    let ops_per_sec = iterations as f64 / elapsed;
    println!("| {name} | {iterations} | {ops_per_sec:.0} |");
    ops_per_sec >= MIN_OPS_PER_SEC
}

fn main() {
    let iterations: u32 = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(100_000)
        .max(1);

    println!("| Operation | Iterations | Ops/sec |");
    println!("|---|---:|---:|");
    let mut ok = true;

    // Distinct clients: hash-map insert path.
    let limiter = limiter();
    let mut host: u32 = 0;
    ok &= bench("check_limit (distinct IPs)", iterations, || {
        host = host.wrapping_add(1);
        let ip = IpAddr::V4(Ipv4Addr::from(0xCB00_7100u32.wrapping_add(host % 65_536)));
        let _ = limiter.check_limit(ip, u32::MAX);
    });

    // Same client: counter increment path.
    let limiter = limiter();
    let client = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7));
    ok &= bench("check_limit (same IP)", iterations, || {
        let _ = limiter.check_limit(client, u32::MAX);
    });

    // Whitelisted loopback: bypass path used by health checks.
    let limiter = limiter();
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    ok &= bench("check_limit (whitelisted)", iterations, || {
        let _ = limiter.check_limit(loopback, 1);
    });

    if !ok {
        eprintln!("FAIL rate limiter throughput below {MIN_OPS_PER_SEC:.0} ops/sec floor");
        std::process::exit(1);
    }
}
