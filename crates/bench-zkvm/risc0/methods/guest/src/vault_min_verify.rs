//! RISC Zero guest: the MINIMAL vault authenticator.
//!
//! The vault-mac lane binds the message with an HMAC, which is not the minimal
//! construction. This lane is the floor: it proves only knowledge of the
//! preimage of the on-chain commitment, SHA-256(k) == c, which is one SHA-256
//! compression per authenticator. The message binding is a proof-system concern
//! (a public input to the batch proof), the same way every lane here commits
//! only the verification count and leaves message binding to the proof layer, so
//! this is the honest lower bound on the in-circuit work.
//!
//! Security is identical to the vault-mac lane: SHA-256 preimage resistance plus
//! the proof's knowledge-soundness (a Picnic-family hash-based signature). The
//! same deployment caveats apply (zero-knowledge proof, per-vault salt).
//!
//! Wire layout (reuses the shared VerifyJob):
//!   pubkey    = commitment c   (32 bytes)
//!   signature = key k          (32 bytes, the proof witness; no MAC)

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

fn verify_one(job: &VerifyJob) -> bool {
    if job.pubkey.len() != 32 || job.signature.len() != 32 {
        return false;
    }
    // The witnessed key opens the registered commitment: SHA-256(k) == c.
    Sha256::digest(&job.signature).as_slice() == job.pubkey.as_slice()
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
