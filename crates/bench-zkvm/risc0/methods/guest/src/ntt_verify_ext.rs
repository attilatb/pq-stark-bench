//! Probe guest C: the HONEST verifier. Same Schwartz-Zippel check as ntt_verify,
//! but the challenge lives in F_{q^6}, giving ~128-bit soundness in one shot
//! instead of the base field's ~14 bits. Its cycles versus ntt_compute answer
//! the real question: does verify-don't-compute still win once soundness is paid
//! for, for a single polynomial product?

use ntt_ring::{verify_product_ext, Ext, Poly, EXT_K, N};
use risc0_zkvm::guest::env;

#[derive(serde::Serialize, serde::Deserialize)]
struct Job {
    a: Vec<u32>,
    b: Vec<u32>,
    c: Vec<u32>,
    h: Vec<u32>,
    r: Vec<u32>,
}

fn main() {
    let job: Job = env::read();
    let mut a: Poly = [0u32; N];
    let mut b: Poly = [0u32; N];
    let mut c: Poly = [0u32; N];
    let mut r: Ext = [0u32; EXT_K];
    a.copy_from_slice(&job.a);
    b.copy_from_slice(&job.b);
    c.copy_from_slice(&job.c);
    r.copy_from_slice(&job.r);

    let ok = verify_product_ext(&a, &b, &c, &job.h, &r);
    env::commit(&ok);
}
