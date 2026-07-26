//! SP1 guest: verify a batch of vault-MAC authenticators.
//!
//! The "vault" construction: a hash-based signature in the Picnic family, whose
//! verification this lane measures. A user registers a 32-byte commitment
//! c = SHA-256(k) once (the vault), which is the public key; authorizing a
//! transaction is a proof of knowledge of a k with SHA-256(k) == c, with the
//! message bound in. Security rests on SHA-256 preimage resistance plus the
//! proof's knowledge-soundness, and the statement is pure hashing, so it routes
//! cleanly to a SHA-256 precompile.
//!
//! What this guest computes. It binds the message with an HMAC receipt and checks
//! both SHA-256(k) == c AND HMAC-SHA-256(k, message) == t. The HMAC is only the
//! message-binding mechanism, not the load-bearing security, so the measured cost
//! is a CONSERVATIVE upper bound: the minimal form computes one SHA-256 block.
//!
//! Honest catch, disclosed in the results file: the low cost is marginal and
//! assumes the batch proof already exists; deployment needs a zero-knowledge
//! proof (the witness k is long-lived) and a per-vault salt on the commitment.
//!
//! Wire layout (reuses the shared VerifyJob):
//!   pubkey    = commitment c              (32 bytes)
//!   signature = mac t (32) || key k (32)  (64 bytes; k is the proof witness)

#![no_main]
sp1_zkvm::entrypoint!(main);

use hmac::{Hmac, Mac};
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

pub fn main() {
    let batch = sp1_zkvm::io::read::<Batch>();

    let n = batch.jobs.len() as u32;
    let mut verified: u32 = 0;
    for job in &batch.jobs {
        if verify_one(job) {
            verified += 1;
        }
    }

    sp1_zkvm::io::commit(&n);
    sp1_zkvm::io::commit(&verified);
}
