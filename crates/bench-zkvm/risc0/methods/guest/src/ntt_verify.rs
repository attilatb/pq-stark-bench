//! Probe guest B: VERIFY a polynomial product with a Schwartz-Zippel identity
//! check, inside the circuit. The product c and quotient h are computed on the
//! host and passed as hints; the guest only evaluates a, b, c, h at a challenge
//! r and checks a(r)b(r) == c(r) + (r^N+1)h(r). This is the O(n) work that
//! replaces the transform. Its cycle count versus ntt_compute is the probe.
//!
//! This measures the BASE-FIELD verifier (challenge in Z_q, ~23-bit soundness).
//! A deployed version draws r from a field extension for real soundness; that
//! constant-factor tax is the next thing to measure.

use ntt_ring::{verify_product, Poly, N};
use risc0_zkvm::guest::env;

#[derive(serde::Serialize, serde::Deserialize)]
struct Job {
    a: Vec<u32>,
    b: Vec<u32>,
    c: Vec<u32>,
    h: Vec<u32>,
    r: u32,
}

fn main() {
    let job: Job = env::read();
    let mut a: Poly = [0u32; N];
    let mut b: Poly = [0u32; N];
    let mut c: Poly = [0u32; N];
    a.copy_from_slice(&job.a);
    b.copy_from_slice(&job.b);
    c.copy_from_slice(&job.c);

    let ok = verify_product(&a, &b, &c, &job.h, job.r);
    env::commit(&ok);
}
