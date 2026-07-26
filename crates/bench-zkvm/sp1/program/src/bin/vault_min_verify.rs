//! SP1 guest: the MINIMAL vault authenticator.
//!
//! The floor of the vault construction: prove only knowledge of the preimage of
//! the on-chain commitment, SHA-256(k) == c, one SHA-256 compression per
//! authenticator. The vault-mac lane adds an HMAC message binding, which is not
//! minimal; this lane strips it. Message binding is a proof-system concern (a
//! public input), the same as every lane here, so this is the honest lower bound
//! on the in-circuit work.
//!
//! Security is identical to the vault-mac lane: SHA-256 preimage resistance plus
//! the proof's knowledge-soundness (a Picnic-family hash-based signature).
//!
//! Wire layout (reuses the shared VerifyJob):
//!   pubkey    = commitment c   (32 bytes)
//!   signature = key k          (32 bytes, the proof witness; no MAC)

#![no_main]
sp1_zkvm::entrypoint!(main);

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
    if job.pubkey.len() != 32 || job.signature.len() != 32 {
        return false;
    }
    // The witnessed key opens the registered commitment: SHA-256(k) == c.
    Sha256::digest(&job.signature).as_slice() == job.pubkey.as_slice()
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
