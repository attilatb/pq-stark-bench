//! Probe guest D: the fairest verify-don't-compute variant. Instead of one
//! expensive extension challenge, use t independent BASE-field challenges. Each
//! gives ~14-bit soundness, so t of them give ~14t bits (t=10 -> ~140-bit). This
//! avoids extension arithmetic entirely, giving verify-don't-compute its best
//! shot. Its cycles versus ntt_compute are the airtight test.

use ntt_ring::{verify_product, Poly, N};
use risc0_zkvm::guest::env;

#[derive(serde::Serialize, serde::Deserialize)]
struct Job {
    a: Vec<u32>,
    b: Vec<u32>,
    c: Vec<u32>,
    h: Vec<u32>,
    challenges: Vec<u32>,
}

fn main() {
    let job: Job = env::read();
    let mut a: Poly = [0u32; N];
    let mut b: Poly = [0u32; N];
    let mut c: Poly = [0u32; N];
    a.copy_from_slice(&job.a);
    b.copy_from_slice(&job.b);
    c.copy_from_slice(&job.c);

    let mut all_ok = true;
    for &r in &job.challenges {
        if !verify_product(&a, &b, &c, &job.h, r) {
            all_ok = false;
        }
    }
    env::commit(&all_ok);
}
