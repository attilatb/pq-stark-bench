# NTT probe: does "verify, don't compute" beat computing the NTT in a zkVM?

Status: measured negative result, July 2026. RISC Zero, execute mode, on the
project's M3 Max. Reproduce with `just` or the command at the end.

## The question

Verifying post-quantum lattice signatures (ML-DSA, Falcon) inside a general
zkVM is dominated by the NTT: the polynomial multiplication in Z_q that these
schemes run, computed in guest software, is roughly half the verification cost
and has no accelerator on any general-purpose prover. The tempting idea: don't
compute the NTT in-circuit at all. Compute each polynomial product on the host,
pass it in as a hint, and have the circuit only *verify* it with a
Schwartz-Zippel identity check, which is O(n) instead of the transform's
O(n log n). The existing state of the art still computes the NTT and only uses
such a check as a validity test; nobody had removed the NTT from the trace and
measured the result. This probe does.

## Setup

Ring: R_q = Z_q[x]/(x^256 + 1), q = 8380417 (the ML-DSA / Dilithium ring). The
host computes the product c and quotient h with a * b = c + (x^256 + 1) * h over
Z_q, and hints them in. The circuit checks a(r) b(r) = c(r) + (r^256 + 1) h(r) at
a challenge r, by Horner. All arithmetic (host and guest) is the same shared
`ntt-ring` crate, pinned correct by tests: NTT-multiply equals schoolbook, and
the verifier accepts a true product and rejects a tampered one.

The soundness of one such check is at most (degree)/|field| = 510/|field|. In the
base field |field| = q ~= 2^23, so a single base-field check is only ~14-bit
sound: useless. Real security needs either a challenge from a field extension, or
many independent base-field challenges.

## Measured (single polynomial product, RISC Zero cycles)

| Lane | Cycles | vs compute | Secure? |
|---|---|---|---|
| ntt_compute (in-circuit NTT multiply) | 1,621,176 | baseline | yes |
| ntt_verify (base field) | 348,476 | 4.65x cheaper | no, ~14-bit |
| ntt_verify_ext (challenge in F_q^6) | 8,872,428 | 5.47x more | yes, ~128-bit |
| ntt_verify_multi (10 base challenges) | 2,465,580 | 1.52x more | yes, ~140-bit |

## Finding

**At real (128-bit+) soundness, verify-don't-compute loses to computing the NTT,
both ways it can be made secure.** The base-field "4.65x cheaper" is a mirage: it
buys ~14-bit soundness, which a forger defeats in ~16 thousand tries. Paying for
real security inverts the result:

- A single degree-6 extension challenge (~128-bit) costs 5.47x more than the NTT,
  because each extension multiply is ~36 base multiplies.
- Ten independent base-field challenges (~140-bit), which avoid extension
  arithmetic entirely and are the fairest variant, still cost 1.52x more than the
  NTT, and that is before the extra hint data (c and h) they must read.

The reason is a clean counting argument. The verify saves a log(n) factor
(O(n log n) transform becomes O(n) evaluation), but real soundness forces either
a degree-k extension (multiplying arithmetic cost by ~k^2) or t repeated checks
(multiplying by t). For n = 256, log n = 8, while the soundness multiplier needed
to reach 128 bits from a 23-bit field is larger than 8. The overhead you add for
security exceeds the log(n) you save. Amortizing one challenge across a full
verification's ~16 products does not rescue it: the per-product Horner
evaluations, which dominate, do not amortize, and a matrix-structure analysis
(sharing the vector's evaluations across rows, precomputing the public matrix's
evaluations) still leaves the verify above the compute.

## What this redirects to

Do not avoid the NTT. Make it cheap. The real lever is a native Z_q butterfly
precompile for a general zkVM, where the key fact is that the lattice modulus
(23 bits for Dilithium, 14 for Falcon) fits inside the prover's own field
(BabyBear, 31 bits), so a coefficient is a single field element and a butterfly
is a handful of constraints. That is the zkVM analogue of the NTT precompile the
Ethereum community is pursuing for the EVM (EIP-7885), and it is the direction
this probe clears the way for. A full interactive-proof coprocessor for the NTT
(GKR / sum-check) is a separate, higher-risk route that this probe does not rule
out.

## Honest limitations

- Single polynomial product, RISC Zero only. The counting argument is prover- and
  scheme-agnostic, but the exact ratios are RISC Zero, execute mode.
- The extension multiply is naive schoolbook (~36 base multiplies). Karatsuba or a
  tower field could roughly halve it, to a ~2.7x loss, still a loss.
- Base multiplication is a plain u64 mod q on both sides, so the comparison is
  fair; a modmul precompile would speed both, and the counting argument (verify
  does more multiplies) is unchanged.
- The batching and matrix-amortization claims are analysis on the measured
  per-operation costs, not a separate measurement.

## Reproduce

```
cd crates/bench-zkvm/risc0
cargo run --release -p pqb-risc0-host --bin ntt_probe
cargo test -p ntt-ring   # the arithmetic is pinned correct by these tests
```
