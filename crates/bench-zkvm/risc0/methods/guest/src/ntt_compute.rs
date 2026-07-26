//! Probe guest A: COMPUTE a polynomial product in the Dilithium ring with an
//! NTT, inside the circuit. This is the O(n log n) work the "verify, don't
//! compute" trick tries to avoid. Its cycle count is the baseline to beat.

use ntt_ring::{addq, ntt_multiply, Poly, N};
use risc0_zkvm::guest::env;

#[derive(serde::Serialize, serde::Deserialize)]
struct Job {
    a: Vec<u32>,
    b: Vec<u32>,
}

fn main() {
    let job: Job = env::read();
    let mut a: Poly = [0u32; N];
    let mut b: Poly = [0u32; N];
    a.copy_from_slice(&job.a);
    b.copy_from_slice(&job.b);

    let c = ntt_multiply(&a, &b);

    // Commit a checksum so the transform cannot be optimized away.
    let sum = c.iter().fold(0u32, |acc, &x| addq(acc, x));
    env::commit(&sum);
}
