//! SP1 host: measures the cost of verifying signatures in-circuit.
//!
//! Usage: sp1-bench <scheme> <mode> [N]
//!   scheme: ed25519 | falcon512 | mldsa44
//!   mode:   execute | prove
//!   N:      batch size, default 1
//!
//! `execute` runs the guest for a deterministic instruction (cycle) count and
//! nothing else. `prove` additionally generates a proof and measures wall-clock,
//! proof size, peak memory and verify time. SP1 has no GPU path on Apple
//! Silicon, so proving here is scalar CPU and slow; cycle counts are the cheap
//! and machine-independent signal.

use pqb_core::{env as pqbenv, time};
use pqb_zkvm_common::{
    Batch, Cost, Family, Prover, Scheme, SecurityBits, SecurityKind, Status, Topology, Workload,
    ZkvmResultsFile,
};
use serde::{Deserialize, Serialize};
// Aliased because pqb_zkvm_common also exports a `Prover` (the results-schema
// struct). This one is the SP1 trait that provides execute/prove/setup/verify.
use sp1_sdk::blocking::{Prover as _Sp1Prover, ProverClient};
use sp1_sdk::{include_elf, Elf, SP1Stdin};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::time::SystemTime;

/// The ELF for a scheme's guest. Elf is cheap to clone, so this is called at
/// each use site (execute, and again for proving).
fn elf_for(scheme: &str) -> Elf {
    match scheme {
        "ed25519" => include_elf!("ed25519_verify"),
        "falcon512" => include_elf!("falcon512_verify"),
        "mldsa44" => include_elf!("mldsa44_verify"),
        "mldsa44accel" => include_elf!("mldsa44_accel_verify"),
        "slhdsa128s" => include_elf!("slhdsa128s_verify"),
        "slhdsa128saccel" => include_elf!("slhdsa128s_accel_verify"),
        "vaultmac" => include_elf!("vault_mac_verify"),
        "vaultmacaccel" => include_elf!("vault_mac_accel_verify"),
        "vaultmin" => include_elf!("vault_min_verify"),
        "vaultminaccel" => include_elf!("vault_min_accel_verify"),
        other => panic!("unknown scheme: {other}"),
    }
}

#[derive(Serialize, Deserialize)]
struct VerifyJob {
    message: Vec<u8>,
    pubkey: Vec<u8>,
    signature: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct GuestBatch {
    jobs: Vec<VerifyJob>,
}

fn canonical_message(pubkey: &[u8]) -> Vec<u8> {
    tx_format::signing_preimage(1, 42, pubkey, &[0xAB; 32], 1_000_000, 1_000, &[0u8; 32])
}

struct SchemeDef {
    name: &'static str,
    family: Family,
    spec: &'static str,
    crate_name: &'static str,
    crate_version: &'static str,
    hash_primitive: &'static str,
    /// Precompiles this build is expected to use. Empty for stock builds.
    precompiles: &'static [&'static str],
    /// Which precompile syscall this build must fire at least once, so the host
    /// can assert the accelerator actually engaged rather than assume it. None
    /// for stock builds.
    expect_precompile: Option<ExpectPrecompile>,
    caveats: &'static [&'static str],
}

#[derive(Clone, Copy, PartialEq)]
enum ExpectPrecompile {
    /// Keccak-f[1600], used by SHAKE-256 (ML-DSA, Falcon).
    Keccak,
    /// SHA-256 extend/compress (SLH-DSA-SHA2).
    Sha256,
}

fn scheme_def(scheme: &str) -> SchemeDef {
    match scheme {
        "ed25519" => SchemeDef {
            name: "ed25519",
            family: Family::Classical,
            spec: "RFC 8032 (classical, not post-quantum)",
            crate_name: "ed25519-dalek",
            crate_version: "2.1",
            hash_primitive: "SHA-512",
            precompiles: &[],
            expect_precompile: None,
            caveats: &["stock ed25519-dalek: no curve25519 precompile, the honest worst case"],
        },
        "falcon512" => SchemeDef {
            name: "falcon-512",
            family: Family::Lattice,
            spec: "NIST selected. FIPS 206 not published as of 2026-07-23.",
            crate_name: "fn-dsa-vrfy",
            crate_version: "0.4.0",
            hash_primitive: "SHAKE-256",
            precompiles: &[],
            expect_precompile: None,
            caveats: &[
                "verification is integer-only; signing is done on the host",
                "no lattice or NTT precompile on this prover",
            ],
        },
        "mldsa44" => SchemeDef {
            name: "ml-dsa-44",
            family: Family::Lattice,
            spec: "NIST FIPS 204",
            crate_name: "fips204",
            crate_version: "0.4.6",
            hash_primitive: "SHAKE-256",
            precompiles: &[],
            expect_precompile: None,
            caveats: &[
                "stock: no SHAKE precompile reaches fips204, so SHAKE runs as plain RISC-V",
                "no lattice or NTT precompile on this prover",
            ],
        },
        "mldsa44accel" => SchemeDef {
            name: "ml-dsa-44-accel",
            family: Family::Lattice,
            spec: "NIST FIPS 204",
            crate_name: "fips204 + sp1-patches sha3",
            crate_version: "0.4.6 / patch-sha3-0.10.8-sp1-6.2.0",
            hash_primitive: "SHAKE-256",
            precompiles: &["keccak"],
            expect_precompile: Some(ExpectPrecompile::Keccak),
            caveats: &[
                "accelerated: fips204 SHAKE-256 routed to SP1's KECCAK_PERMUTE precompile",
                "only the hashing is accelerated; the lattice NTT still runs as plain RISC-V",
            ],
        },
        "slhdsa128s" => SchemeDef {
            name: "slh-dsa-sha2-128s",
            family: Family::Hash,
            spec: "NIST FIPS 205",
            crate_name: "fips205",
            crate_version: "0.4.1",
            hash_primitive: "SHA-256",
            precompiles: &[],
            expect_precompile: None,
            caveats: &[
                "stock: no SHA-256 precompile is routed to fips205, so it runs as plain RISC-V",
                "hash-based: verification is dominated by SHA-256",
            ],
        },
        "slhdsa128saccel" => SchemeDef {
            name: "slh-dsa-sha2-128s-accel",
            family: Family::Hash,
            spec: "NIST FIPS 205",
            crate_name: "fips205 + sp1-patches sha2",
            crate_version: "0.4.1 / patch-sha2-0.10.9-sp1-6.2.0",
            hash_primitive: "SHA-256",
            precompiles: &["sha256"],
            expect_precompile: Some(ExpectPrecompile::Sha256),
            caveats: &[
                "accelerated: fips205 SHA-256 routed to SP1's SHA_EXTEND/SHA_COMPRESS precompile",
                "hash-based scheme: verification is almost entirely SHA-256, so most of it accelerates",
            ],
        },
        "vaultmac" => SchemeDef {
            name: "vault-mac",
            family: Family::Hash,
            spec: "Picnic-family hash-based signature: proof of knowledge of a SHA-256 preimage, message-bound with HMAC",
            crate_name: "hmac + sha2",
            crate_version: "0.12 / 0.10",
            hash_primitive: "SHA-256",
            precompiles: &[],
            expect_precompile: None,
            caveats: &[
                "stock: no SHA-256 precompile is routed, so the hashing runs as plain RISC-V",
                "a Picnic-family hash-based signature: the public key is the on-chain commitment and the signature is the proof of knowledge of its preimage; the low cost is marginal, assuming a batch proof already exists",
                "security rests on SHA-256 preimage resistance plus the proof's knowledge-soundness, the most conservative assumption here (not HMAC unforgeability)",
                "measured with an HMAC message binding, which is not the minimal construction, so this is a conservative upper bound",
                "deployment needs a zk-STARK (the witness key is long-lived) and a per-vault salt on the commitment against multi-target Grover",
                "on-chain footprint is the amortized rollup figure; the fully-post-quantum batch proof is kilobytes, not the 256-byte pairing wrapper",
            ],
        },
        "vaultmacaccel" => SchemeDef {
            name: "vault-mac-accel",
            family: Family::Hash,
            spec: "Picnic-family hash-based signature: proof of knowledge of a SHA-256 preimage, message-bound with HMAC",
            crate_name: "hmac + sha2 + sp1-patches sha2",
            crate_version: "0.12 / 0.10 / patch-sha2-0.10.9-sp1-6.2.0",
            hash_primitive: "SHA-256",
            precompiles: &["sha256"],
            expect_precompile: Some(ExpectPrecompile::Sha256),
            caveats: &[
                "accelerated: the SHA-256 work routes to SP1's SHA_EXTEND / SHA_COMPRESS precompile; the residual is serde and IO glue that does not accelerate",
                "a Picnic-family hash-based signature; security rests on SHA-256 preimage resistance plus the proof's knowledge-soundness",
                "measured with an HMAC message binding, which is not the minimal construction, so this is a conservative upper bound",
            ],
        },
        "vaultmin" => SchemeDef {
            name: "vault-min",
            family: Family::Hash,
            spec: "Picnic-family hash-based signature, minimal form: proof of knowledge of a SHA-256 preimage, no HMAC",
            crate_name: "sha2",
            crate_version: "0.10",
            hash_primitive: "SHA-256",
            precompiles: &[],
            expect_precompile: None,
            caveats: &[
                "stock: no SHA-256 precompile is routed, so the hashing runs as plain RISC-V",
                "the minimal vault: one SHA-256 commitment opening per authenticator, the floor of the construction (the vault-mac lane adds a redundant HMAC)",
                "a Picnic-family hash-based signature; security rests on SHA-256 preimage resistance plus the proof's knowledge-soundness",
                "message binding is a proof-layer public input, not extra in-circuit hashing (the same convention as every lane here)",
                "deployment needs a zk-STARK (the witness key is long-lived) and a per-vault salt on the commitment against multi-target Grover",
            ],
        },
        "vaultminaccel" => SchemeDef {
            name: "vault-min-accel",
            family: Family::Hash,
            spec: "Picnic-family hash-based signature, minimal form: proof of knowledge of a SHA-256 preimage, no HMAC",
            crate_name: "sha2 + sp1-patches sha2",
            crate_version: "0.10 / patch-sha2-0.10.9-sp1-6.2.0",
            hash_primitive: "SHA-256",
            precompiles: &["sha256"],
            expect_precompile: Some(ExpectPrecompile::Sha256),
            caveats: &[
                "accelerated: the single SHA-256 commitment opening routes to SP1's SHA_EXTEND / SHA_COMPRESS precompile; the residual is serde and IO glue that does not accelerate",
                "the minimal vault: the floor of the construction, one SHA-256 per authenticator",
                "a Picnic-family hash-based signature; security rests on SHA-256 preimage resistance plus the proof's knowledge-soundness",
            ],
        },
        other => panic!("unknown scheme: {other}. Use ed25519 | falcon512 | mldsa44 | mldsa44accel | slhdsa128s | slhdsa128saccel | vaultmac | vaultmacaccel | vaultmin | vaultminaccel"),
    }
}

fn build_batch(scheme: &str, n: u32) -> GuestBatch {
    match scheme {
        "ed25519" => build_ed25519(n),
        "falcon512" => build_falcon512(n),
        "mldsa44" | "mldsa44accel" => build_mldsa44(n),
        "slhdsa128s" | "slhdsa128saccel" => build_slhdsa128s(n),
        "vaultmac" | "vaultmacaccel" => build_vault(n),
        "vaultmin" | "vaultminaccel" => build_vaultmin(n),
        other => panic!("unknown scheme: {other}"),
    }
}

/// Build N minimal vault authenticators: a fresh key and its commitment, no
/// HMAC. The wire signature is just the 32-byte key (the proof witness).
fn build_vaultmin(n: u32) -> GuestBatch {
    use rand_core::RngCore;
    use sha2::{Digest, Sha256};
    let mut jobs = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let mut key = [0u8; 32];
        rand_core::OsRng.fill_bytes(&mut key);
        let commitment = Sha256::digest(key);
        let message = canonical_message(commitment.as_slice());
        jobs.push(VerifyJob {
            message,
            pubkey: commitment.as_slice().to_vec(),
            signature: key.to_vec(),
        });
    }
    GuestBatch { jobs }
}

fn build_ed25519(n: u32) -> GuestBatch {
    use ed25519_dalek::{Signer, SigningKey};
    let mut rng = rand_core::OsRng;
    let mut jobs = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let sk = SigningKey::generate(&mut rng);
        let pubkey = sk.verifying_key().to_bytes();
        let message = canonical_message(&pubkey);
        let signature = sk.sign(&message).to_bytes();
        jobs.push(VerifyJob {
            message,
            pubkey: pubkey.to_vec(),
            signature: signature.to_vec(),
        });
    }
    GuestBatch { jobs }
}

fn build_falcon512(n: u32) -> GuestBatch {
    use fn_dsa::{
        sign_key_size, signature_size, vrfy_key_size, KeyPairGenerator, KeyPairGeneratorStandard,
        SigningKey, SigningKeyStandard, DOMAIN_NONE, FN_DSA_LOGN_512, HASH_ID_RAW,
    };
    let logn = FN_DSA_LOGN_512;
    let mut jobs = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let mut kg = KeyPairGeneratorStandard::default();
        let mut sk_buf = vec![0u8; sign_key_size(logn)];
        let mut vk_buf = vec![0u8; vrfy_key_size(logn)];
        kg.keygen(logn, &mut rand_core::OsRng, &mut sk_buf, &mut vk_buf);
        let message = canonical_message(&vk_buf);
        let mut sk = SigningKeyStandard::decode(&sk_buf).expect("falcon signing key");
        let mut sig = vec![0u8; signature_size(logn)];
        sk.sign(
            &mut rand_core::OsRng,
            &DOMAIN_NONE,
            &HASH_ID_RAW,
            &message,
            &mut sig,
        );
        jobs.push(VerifyJob {
            message,
            pubkey: vk_buf,
            signature: sig,
        });
    }
    GuestBatch { jobs }
}

fn build_mldsa44(n: u32) -> GuestBatch {
    use fips204::ml_dsa_44;
    use fips204::traits::{SerDes, Signer};
    let mut jobs = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let (pk, sk) = ml_dsa_44::try_keygen().expect("ml-dsa-44 keygen");
        let pubkey = pk.into_bytes().to_vec();
        let message = canonical_message(&pubkey);
        let sig = sk.try_sign(&message, b"").expect("ml-dsa-44 sign");
        jobs.push(VerifyJob {
            message,
            pubkey,
            signature: sig.to_vec(),
        });
    }
    GuestBatch { jobs }
}

fn build_slhdsa128s(n: u32) -> GuestBatch {
    use fips205::slh_dsa_sha2_128s;
    use fips205::traits::{SerDes, Signer};
    let mut jobs = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let (pk, sk) = slh_dsa_sha2_128s::try_keygen().expect("slh-dsa keygen");
        let pubkey = pk.into_bytes().to_vec();
        let message = canonical_message(&pubkey);
        let sig = sk.try_sign(&message, b"", true).expect("slh-dsa sign");
        jobs.push(VerifyJob {
            message,
            pubkey,
            signature: sig.to_vec(),
        });
    }
    GuestBatch { jobs }
}

/// Build N independent vault-MAC authenticators, one fresh key per transaction,
/// so the batch is the fair analogue of N independent signatures.
///
/// For each: a random key k, its registered commitment c = SHA-256(k), the
/// canonical transaction message (using c as the on-chain "from" address), and
/// the receipt t = HMAC-SHA-256(k, message). The wire signature is t || k, where
/// k is the proof witness the guest checks against the commitment.
fn build_vault(n: u32) -> GuestBatch {
    use hmac::{Hmac, Mac};
    use rand_core::RngCore;
    use sha2::{Digest, Sha256};
    let mut jobs = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let mut key = [0u8; 32];
        rand_core::OsRng.fill_bytes(&mut key);
        let commitment = Sha256::digest(key);
        let message = canonical_message(commitment.as_slice());
        let mut mac =
            <Hmac<Sha256> as Mac>::new_from_slice(&key).expect("hmac accepts any key length");
        mac.update(&message);
        let tag = mac.finalize().into_bytes();
        let mut signature = Vec::with_capacity(64);
        signature.extend_from_slice(&tag);
        signature.extend_from_slice(&key);
        jobs.push(VerifyJob {
            message,
            pubkey: commitment.as_slice().to_vec(),
            signature,
        });
    }
    GuestBatch { jobs }
}

fn repo_root() -> PathBuf {
    // CARGO_MANIFEST_DIR is crates/bench-zkvm/sp1/script.
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for _ in 0..4 {
        p = p.parent().map(PathBuf::from).unwrap_or(p);
    }
    p
}

fn main() {
    let scheme_arg = std::env::args().nth(1).unwrap_or_else(|| "ed25519".into());
    let mode = std::env::args().nth(2).unwrap_or_else(|| "execute".into());
    let batch_size: u32 = std::env::args()
        .nth(3)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1);

    let def = scheme_def(&scheme_arg);
    let proving = mode == "prove";

    eprintln!(
        "PQ-STARK-BENCH sp1 lane: {} verify, mode={mode}, N={batch_size}",
        def.name
    );

    // Proving on SP1 has no GPU path on Apple Silicon, so a cross-prover
    // wall-clock comparison must run on Linux x86 where both provers have
    // comparable backends (see docs/METHODOLOGY.md). This lane therefore
    // measures cycle counts only, which are deterministic and machine
    // independent. `prove` is intentionally not implemented here.
    if proving {
        panic!(
            "SP1 proving is deferred to the Linux x86 fairness run; this lane is execute-only. \
             Use mode=execute."
        );
    }

    let batch = build_batch(&scheme_arg, batch_size);
    let mut stdin = SP1Stdin::new();
    stdin.write(&batch);

    let client = ProverClient::from_env();

    // --- Execute: deterministic instruction count, no proving. ---
    eprintln!("executing guest for cycle count ...");
    let (public_values, report) = client
        .execute(elf_for(&scheme_arg), stdin)
        .run()
        .expect("guest execution");
    let cycles = report.total_instruction_count();
    eprintln!("  instruction count (cycles): {cycles}");

    // Assert the expected precompile actually fired for accelerated builds, do
    // not assume it. A patch that silently failed to route would leave this
    // count at zero and quietly inflate the number.
    use sp1_core_executor::SyscallCode;
    let keccak_calls = report.syscall_counts[SyscallCode::KECCAK_PERMUTE];
    let sha256_calls = report.syscall_counts[SyscallCode::SHA_EXTEND];
    eprintln!("  precompile calls: KECCAK_PERMUTE={keccak_calls}, SHA_EXTEND={sha256_calls}");
    let precompile_assert_passed = match def.expect_precompile {
        Some(ExpectPrecompile::Keccak) => {
            assert!(
                keccak_calls > 0,
                "{} declared the Keccak precompile but fired it 0 times: the patch did not route",
                def.name
            );
            true
        }
        Some(ExpectPrecompile::Sha256) => {
            assert!(
                sha256_calls > 0,
                "{} declared the SHA-256 precompile but fired it 0 times: the patch did not route",
                def.name
            );
            true
        }
        None => false,
    };

    // Read the committed values back in the order the guest committed them.
    let mut pv = public_values;
    let n_committed = pv.read::<u32>();
    let verified = pv.read::<u32>();
    assert_eq!(n_committed, batch_size, "guest saw a different batch size");
    assert_eq!(
        verified, batch_size,
        "guest did not verify every signature: {verified}/{batch_size}"
    );

    let prove_ms: Option<f64> = None;
    let peak_ram_mb: Option<f64> = None;
    let proof_bytes: Option<usize> = None;
    let verify_ms: Option<f64> = None;

    // --- Assemble and write the results file. ---
    let environment = pqbenv::capture();
    let backend = if !proving { "none" } else { "cpu-scalar" };

    let mut toolchain = BTreeMap::new();
    toolchain.insert("sp1".to_string(), "6.3.1".to_string());
    toolchain.insert("rustc".to_string(), environment.rustc.clone());

    let mut caveats = vec![
        "cycle counts are deterministic and machine independent".to_string(),
        "SP1 cycles are RV64IM instruction counts, not comparable to RISC Zero cycles".to_string(),
    ];
    caveats.extend(def.caveats.iter().map(|c| c.to_string()));
    if proving {
        caveats.push(
            "SP1 has no GPU path on Apple Silicon, so this wall-clock is scalar CPU".to_string(),
        );
        caveats.push(
            "wall-clock and peak RAM are hardware-class local-m3max, not comparable across machines"
                .to_string(),
        );
    }

    let workload = Workload {
        scheme: Scheme {
            name: def.name.into(),
            family: def.family,
            spec: def.spec.into(),
            crate_name: def.crate_name.into(),
            crate_version: def.crate_version.into(),
            hash_primitive: def.hash_primitive.into(),
            conformant: true,
            prerelease: false,
        },
        prover: Prover {
            name: "sp1".into(),
            version: "6.3.1".into(),
            isa: "riscv64im".into(),
            backend: backend.into(),
            proof_mode: if proving { "core" } else { "execute" }.into(),
            security_bits: SecurityBits {
                value: None,
                kind: SecurityKind::Unknown,
                source: "SP1 does not publish a single conjectured soundness figure for all modes"
                    .into(),
            },
            segment_limit_po2: None,
            precompiles_used: def.precompiles.iter().map(|p| p.to_string()).collect(),
            precompile_calls: {
                let mut m = BTreeMap::new();
                if keccak_calls > 0 {
                    m.insert("keccak_permute".to_string(), keccak_calls);
                }
                if sha256_calls > 0 {
                    m.insert("sha256_extend".to_string(), sha256_calls);
                }
                m
            },
            precompile_assert_passed,
        },
        batch: Batch {
            n: batch_size,
            topology: Topology::Flat,
            arity: None,
        },
        cost: Cost {
            cycles: Some(cycles),
            cycles_source: Some("ExecutionReport::total_instruction_count".into()),
            total_cycles: None,
            prove_ms,
            peak_ram_mb,
            proof_bytes,
            verify_ms,
        },
        status: Status::Ok,
        abort_reason: None,
        caveats,
    };

    let now = SystemTime::now();
    let host = pqbenv::host_label();
    let run_id = format!(
        "{}-sp1-{}-{}-n{}",
        time::run_id(now, &host),
        def.name,
        mode,
        batch_size
    );

    let file = ZkvmResultsFile {
        run_id: run_id.clone(),
        kind: "zkvm".into(),
        schema_version: 1,
        generated_at: time::rfc3339_utc(now),
        environment,
        toolchain,
        workloads: vec![workload],
    };

    let out_dir = repo_root().join("results").join("zkvm");
    std::fs::create_dir_all(&out_dir).expect("create results dir");
    let out_path = out_dir.join(format!("{run_id}.json"));
    let mut f = std::fs::File::create(&out_path).expect("create results file");
    f.write_all(file.to_json().as_bytes())
        .expect("write results");

    eprintln!();
    eprintln!(
        "  {} N={batch_size}: {cycles} cycles (sp1 RV64IM)",
        def.name
    );
    eprintln!("wrote {}", out_path.display());
}
