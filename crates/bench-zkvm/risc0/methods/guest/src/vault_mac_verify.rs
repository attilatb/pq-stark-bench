//! RISC Zero guest: verify a batch of vault-MAC authenticators.
//!
//! The "vault" construction: a hash-based signature in the Picnic family, whose
//! verification is what this lane measures. It never asks a signature to be
//! small. It asks a hash to do the work, and hashes have no signature-size wall.
//!
//! Scheme. A user registers a 32-byte commitment c = SHA-256(k) once (the
//! "vault"), which is the public key. To authorize a transaction the batch proof
//! shows knowledge of a k with SHA-256(k) == c, with the message bound in. That
//! is exactly the Picnic idea (a signature is a message-bound proof of knowledge
//! of a one-way-function preimage). Its security rests on SHA-256 preimage
//! resistance plus the proof system's knowledge-soundness, the most conservative
//! post-quantum assumption available, and the statement is pure hashing, so it
//! routes cleanly to a SHA-256 precompile.
//!
//! What this guest computes. It binds the message with an HMAC receipt and checks
//! both SHA-256(k) == c AND HMAC-SHA-256(k, message) == t. The HMAC is only the
//! message-binding mechanism, not the load-bearing security (a Fiat-Shamir
//! binding would be cheaper), so the measured cost is a CONSERVATIVE upper bound:
//! the minimal form computes one SHA-256 block, not roughly six.
//!
//! Honest catch, disclosed in the results file: the low cost is a marginal cost
//! that assumes the batch proof already exists (a rollup); deployment requires a
//! zero-knowledge proof because the witness k is long-lived, and a per-vault salt
//! on the commitment against multi-target Grover.
//!
//! Wire layout. Reuses the shared VerifyJob so the host plumbing is identical to
//! every signature lane:
//!   pubkey    = commitment c              (32 bytes, the on-chain vault address)
//!   signature = mac t (32) || key k (32)  (64 bytes; k is the proof witness)

use hmac::{Hmac, Mac};
use risc0_zkvm::guest::env;
use sha2::{Digest, Sha256};

#[derive(serde::Serialize, serde::Deserialize)]
struct VerifyJob {
    message: Vec<u8>,
    pubkey: Vec<u8>,
    signature: Vec<u8>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Batch {
    jobs: Vec<VerifyJob>,
}

/// Verify one vault-MAC authenticator. Returns true only if the witnessed key
/// opens the registered commitment and produces the presented receipt.
fn verify_one(job: &VerifyJob) -> bool {
    if job.pubkey.len() != 32 || job.signature.len() != 64 {
        return false;
    }
    let commitment = &job.pubkey[..];
    let mac = &job.signature[0..32];
    let key = &job.signature[32..64];

    // 1. The witnessed key opens the registered commitment: SHA-256(k) == c.
    let digest = Sha256::digest(key);
    if digest.as_slice() != commitment {
        return false;
    }

    // 2. The receipt authenticates this exact message under that key.
    let mut h = match <Hmac<Sha256> as Mac>::new_from_slice(key) {
        Ok(h) => h,
        Err(_) => return false,
    };
    h.update(&job.message);
    h.verify_slice(mac).is_ok()
}

fn main() {
    let batch: Batch = env::read();

    let n = batch.jobs.len() as u32;
    let mut verified: u32 = 0;
    for job in &batch.jobs {
        if verify_one(job) {
            verified += 1;
        }
    }

    env::commit(&n);
    env::commit(&verified);
}
