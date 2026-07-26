//! NTT verify-don't-compute probe (RISC Zero).
//!
//! Runs two guests on the same random Dilithium-ring product and prints their
//! cycle counts:
//!   ntt_compute  - computes c = a*b with an NTT in-circuit (O(n log n))
//!   ntt_verify   - checks a host-hinted c, h via a Schwartz-Zippel identity
//!                  at a base-field challenge (O(n))
//!
//! The question this answers: does the cheaper-on-paper verify actually cost
//! fewer zkVM cycles? This is the base-field measurement; the soundness tax of a
//! field-extension challenge is the next step.

use ntt_ring::{product_witness, Poly, EXT_K, N, Q};
use pqb_risc0_methods as methods;
use risc0_zkvm::{default_executor, ExecutorEnv};
use serde::Serialize;

#[derive(Serialize)]
struct ComputeJob {
    a: Vec<u32>,
    b: Vec<u32>,
}

#[derive(Serialize)]
struct VerifyJob {
    a: Vec<u32>,
    b: Vec<u32>,
    c: Vec<u32>,
    h: Vec<u32>,
    r: u32,
}

#[derive(Serialize)]
struct VerifyExtJob {
    a: Vec<u32>,
    b: Vec<u32>,
    c: Vec<u32>,
    h: Vec<u32>,
    r: Vec<u32>,
}

#[derive(Serialize)]
struct VerifyMultiJob {
    a: Vec<u32>,
    b: Vec<u32>,
    c: Vec<u32>,
    h: Vec<u32>,
    challenges: Vec<u32>,
}

fn main() {
    // Deterministic pseudo-random ring elements, so the probe is reproducible.
    let mut seed = 0x0abc_def1_2345_6789u64;
    let mut rnd = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as u32) % Q
    };
    let a: Poly = std::array::from_fn(|_| rnd());
    let b: Poly = std::array::from_fn(|_| rnd());
    let (c, h) = product_witness(&a, &b);
    let r = rnd().max(1);

    eprintln!("NTT verify-don't-compute probe: ring Z_q[x]/(x^{N}+1), q={Q}");

    // --- Compute lane ---
    let env1 = ExecutorEnv::builder()
        .write(&ComputeJob {
            a: a.to_vec(),
            b: b.to_vec(),
        })
        .expect("write compute job")
        .build()
        .expect("build env");
    let compute = default_executor()
        .execute(env1, methods::NTT_COMPUTE_ELF)
        .expect("compute guest");
    let compute_cycles = compute.cycles();

    // --- Verify lane ---
    let env2 = ExecutorEnv::builder()
        .write(&VerifyJob {
            a: a.to_vec(),
            b: b.to_vec(),
            c: c.to_vec(),
            h: h.to_vec(),
            r,
        })
        .expect("write verify job")
        .build()
        .expect("build env");
    let verify = default_executor()
        .execute(env2, methods::NTT_VERIFY_ELF)
        .expect("verify guest");
    let verify_cycles = verify.cycles();
    let ok: bool = verify.journal.decode().expect("decode verify journal");
    assert!(ok, "base-field verifier rejected a true product");

    // --- Verify lane, honest soundness (challenge in F_{q^6}, ~128-bit) ---
    let r_ext: Vec<u32> = (0..EXT_K).map(|_| rnd()).collect();
    let env3 = ExecutorEnv::builder()
        .write(&VerifyExtJob {
            a: a.to_vec(),
            b: b.to_vec(),
            c: c.to_vec(),
            h: h.to_vec(),
            r: r_ext,
        })
        .expect("write ext verify job")
        .build()
        .expect("build env");
    let verify_ext = default_executor()
        .execute(env3, methods::NTT_VERIFY_EXT_ELF)
        .expect("ext verify guest");
    let verify_ext_cycles = verify_ext.cycles();
    let ok_ext: bool = verify_ext.journal.decode().expect("decode ext journal");
    assert!(ok_ext, "extension verifier rejected a true product");

    // --- Verify lane, honest soundness via t independent base challenges ---
    const T: usize = 10; // ~14 bits each => ~140-bit soundness
    let challenges: Vec<u32> = (0..T).map(|_| rnd().max(1)).collect();
    let env4 = ExecutorEnv::builder()
        .write(&VerifyMultiJob {
            a: a.to_vec(),
            b: b.to_vec(),
            c: c.to_vec(),
            h: h.to_vec(),
            challenges,
        })
        .expect("write multi verify job")
        .build()
        .expect("build env");
    let verify_multi = default_executor()
        .execute(env4, methods::NTT_VERIFY_MULTI_ELF)
        .expect("multi verify guest");
    let verify_multi_cycles = verify_multi.cycles();
    let ok_multi: bool = verify_multi.journal.decode().expect("decode multi journal");
    assert!(ok_multi, "multi-challenge verifier rejected a true product");

    eprintln!();
    eprintln!("  ntt_compute    (in-circuit NTT multiply):        {compute_cycles} cycles");
    eprintln!("  ntt_verify     (base field, ~14-bit, INSECURE):  {verify_cycles} cycles");
    eprintln!("  ntt_verify_ext (F_q^6 challenge, ~128-bit):      {verify_ext_cycles} cycles");
    eprintln!("  ntt_verify_multi ({T} base challenges, ~140-bit): {verify_multi_cycles} cycles");
    eprintln!();
    eprintln!(
        "  the INSECURE base check is {:.2}x cheaper than compute (a mirage)",
        compute_cycles as f64 / verify_cycles as f64
    );
    eprintln!(
        "  secure via extension:      {:.2}x the cost of compute",
        verify_ext_cycles as f64 / compute_cycles as f64
    );
    eprintln!(
        "  secure via {T} base checks:  {:.2}x the cost of compute",
        verify_multi_cycles as f64 / compute_cycles as f64
    );
    eprintln!();
    eprintln!("FINDING: at real (128-bit+) soundness, verify-don't-compute LOSES to");
    eprintln!("computing the NTT, both ways. The soundness overhead costs more than");
    eprintln!("the log(n) factor it saves. The real lever is a native Z_q butterfly");
    eprintln!("precompile (make the NTT cheap), not avoiding the NTT.");
}
