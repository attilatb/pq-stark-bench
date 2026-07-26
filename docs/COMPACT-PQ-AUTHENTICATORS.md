# Making the per-transaction post-quantum authenticator smaller than a signature

A map of the design space, with measured numbers and cited prior art.

Status: research memo, July 2026. Every external figure is tagged. "MEASURED" is
taken from a scheme spec, benchmark paper, or a run in this repository.
"estimate" is a calculator or analytic figure from a paper, reproduced where
noted. "approx" is a figure not pinned to an exact spec-table cell and to be
confirmed before quoting as measured. Nothing here is invented, and no scheme is
called quantum-safe unless its own literature supports it.

## The problem, stated precisely

A post-quantum transaction has to carry proof that its owner authorized it. The
classical signatures a blockchain uses today are about 64 bytes (Ed25519, ECDSA
secp256k1). The smallest standardized post-quantum signature, Falcon-512
(FN-DSA), is 666 bytes. Posted naively on chain for every transaction, that gap
is the whole problem.

Two costs are easy to conflate and must be separated:

1. The public key, registered once. Falcon's is 897 bytes, ML-DSA-44's is 1,312.
   You register it once and never resend it, exactly as account-based chains do
   today. It is not the recurring cost.
2. The signature, which travels every transaction. This is the recurring cost,
   and the target of everything below.

So the real question is not "can anything beat 666 bytes on chain per
transaction". It is: can the per-transaction authenticator be made much smaller
than a Falcon signature, while staying (a) publicly verifiable by anyone with no
shared secret, and (b) quantum-safe. There are four routes. Three shrink the
authenticator in different ways with different catches, and one is a wall worth
naming so nobody wastes months on it.

## First, a correction: Falcon is not the smallest

There are post-quantum signatures with signatures far smaller than Falcon. The
catch is that each one pays for it somewhere else, and the place it pays is
usually the place that matters most for verifying inside a proof.

| Scheme (NIST level 1) | Signature | Public key | The catch |
|---|---|---|---|
| SQIsign (isogeny) | ~150 to 180 B (approx, round-2) | ~65 B | Verification is roughly two orders of magnitude slower than lattice, and catastrophic to arithmetize inside a proof (isogeny arithmetic over a large-characteristic field, no precompiles). Smallest bytes, worst prover. |
| UOV ov-Ip (multivariate) | 128 B | ~278 KB | The public key is hundreds of kilobytes. Unusable on chain except as a hash commitment. |
| MAYO-1 / MAYO-2 (multivariate) | 454 B / 186 B | 1,420 B / 4,912 B | Young "whipped Oil-and-Vinegar" assumption; simple field-arithmetic verification is proof-friendly, but multivariate has a graveyard of breaks. |
| SNOVA (multivariate) | 248 B | 1,016 B | Dented by 2024 to 2026 cryptanalysis, parameters revised. |
| HAWK-512 (lattice, module-LIP) | 555 B | 1,024 B | The modest, safe win: about 15 percent under Falcon, integer-only, the friendliest of the small schemes to verify in a proof. Newer LIP assumption. |
| Falcon-512 (baseline) | 666 B | 897 B | Standardized (draft). The reference point. |

All sizes are spec figures. **Rainbow, the layered multivariate scheme, was fully
broken** ("Breaking Rainbow Takes a Weekend on a Laptop", Beullens 2022) and
withdrawn, so treat multivariate maturity claims with care. Of the three, only
ML-DSA (FIPS 204) and SLH-DSA (FIPS 205) are published standards; Falcon is
selected for standardization but FIPS 206 is not yet published as of mid-2026.
None of the three is smaller than 666 bytes.

The honest reading: sub-666-byte publicly-verifiable post-quantum signatures
already exist several ways. Size alone is not the hard part. The hard part is the
triangle of small signature, small public key, and cheap verification, and no
known scheme wins all three with a well-tested assumption.

## Why you cannot simply "shrink the signature"

There are proven walls, and knowing where they are tells you where to walk
instead.

- **Isogeny signatures are capped by a real lower bound.** Boneh, Guan, and
  Zhandry, "A Lower Bound on the Length of Signatures Based on Group Actions and
  Generic Isogenies" (EUROCRYPT 2023, eprint 2023/250), prove a length bound of
  Omega(lambda^2 / log lambda) for a broad class of group-action and isogeny
  schemes. SQIsign-style schemes cannot be pushed much smaller without leaving
  that framework.
- **Code-based and MPC-in-the-head signatures pay a Fiat-Shamir tax.** Reaching
  2^-lambda soundness from a sigma protocol costs roughly lambda^2 bits, which is
  why every such scheme (SDitH, CROSS, LESS, MQOM, FAEST) lands in the multi-
  kilobyte range and none competes with Falcon on size.
- **No post-quantum scheme reaches classical (BLS, Ed25519) compactness of about
  48 to 64 bytes while also keeping a small public key and cheap verification.**
  This appears fundamental with current assumptions, not an engineering lag.

The creative move is not to assault these walls. It is to notice that the fourth
route below never asks a signature to be small at all.

## The four routes

### Route 1: pick a smaller standalone signature

Covered above. Real, publicly verifiable, quantum-safe, and sub-666-byte, but you
inherit the triangle and, for anything verified inside a proof, the prover cost.
For our setting the least-bad small choice is HAWK (integer-only lattice, most
proof-tolerable), then the multivariate schemes if their assumptions survive.
SQIsign is excluded from anything verified inside a proof.

### Route 2: aggregate many signatures into one

If one object can stand for many signatures, the amortized per-transaction size
falls. Three regimes, three different catches.

- **General, non-interactive aggregation of independent transactions.** Falcon +
  LaBRADOR ("Aggregating Falcon Signatures with LaBRADOR", CRYPTO 2024, eprint
  2024/311) proves knowledge of N Falcon signatures inside one lattice SNARK. The
  proof is roughly flat in N (about 73 to 89 KB across N from 500 to 8192,
  estimate reproduced from the authors' size calculator; the PSE group reports
  10,000 Falcon-512 signatures in a 74 KB proof), so amortized per transaction it
  crosses below Falcon's 666 bytes around N = 120 and reaches roughly 50 bytes by
  N = 8192. Transparent setup, different signers, different messages. The floor is
  about 40 bytes per signature: Falcon's random salt cannot be compressed and must
  be shipped. Prover cost is the practical weakness.
- **Synchronized multi-signatures.** Chipmunk (CCS 2023) and Lemur (eprint
  2026/1161) drive amortized per-signer cost toward zero (Lemur: about 380 KB for
  2^20 signers), but require all signers to sign the same message at the same
  clock step with stateful keys. That fits consensus and validator attestations,
  not a stream of independent user transactions. (Lemur also re-estimates
  Chipmunk's claimed 112-bit parameters at about 30-bit, so use Lemur's figures.)
- **Interactive and threshold signatures.** Threshold Raccoon (EUROCRYPT 2024,
  about 12.7 KB) and the lattice multi-signatures DOTT and MuSig-L collapse many
  co-signers on one message into one signature, but need online rounds and one
  shared message. They compress co-signers, not independent transactions.

Aggregation genuinely beats 666 bytes for the independent-transaction case, and
it is the standard rollup design. It does not shrink a single user's isolated
receipt.

### Route 3: the vault authenticator (measured in this repository)

This is the sound realization of "register the heavy thing once, authenticate with
a tiny proof". It never asks a signature to be small. It asks a hash to do the
work.

What it actually is, stated correctly. A user registers a 32-byte commitment
c = SHA-256(k) once, on chain: the vault, which is the public key. To authorize a
transaction with message m, the batch proof shows knowledge of a k with
SHA-256(k) = c, with m bound in. This is a hash-based signature in the **Picnic
family**: a signature is a message-bound zero-knowledge proof of knowledge of a
preimage of a one-way function (Picnic, ZKBoo, and the GMW/Fiat-Shamir paradigm),
and here the one-way function is SHA-256 and the commitment is posted on chain.
Its security rests on **SHA-256 (second-)preimage resistance plus the proof
system's knowledge-soundness**, the most conservative post-quantum assumption
available, and the statement is pure hashing, so it routes cleanly to a SHA-256
precompile. It is not a new primitive; the contribution here is measuring its cost
on the same axis as the signatures.

The measured lane binds m with an HMAC receipt (t = HMAC-SHA-256(k, m)) and
verifies both SHA-256(k) = c and the HMAC. That HMAC binding is not the minimal
construction: message binding can instead be folded into the proof's Fiat-Shamir
transcript for free, which would compute one SHA-256 block instead of roughly six.
So the numbers below are a **conservative upper bound**: the approach can be made
cheaper still. HMAC unforgeability is therefore not the load-bearing security
element (an important correction; the earlier framing was wrong on this point),
it is only the message-binding mechanism the benchmark happens to charge for.

Measured here, at N = 1, execute mode, on an Apple M-class laptop (cycle counts
are deterministic and machine independent):

| Prover | Vault, stock | Vault, SHA-256 accel | Cheapest signature (Falcon-512, stock) | Vault is cheaper by |
|---|---|---|---|---|
| RISC Zero (RV32IM) | 61,793 cycles | 34,304 cycles (1.80x) | 1,055,318 cycles | about 17x (stock) |
| SP1 (RV64IM) | 41,001 cycles | 12,697 cycles (3.23x) | 552,817 cycles | about 13x (stock) |

Per-signature cost is flat in batch size (RISC Zero: 61,793 at N=1, 58,473 at
N=64), as expected. The on-chain per-transaction footprint under validity-proof
settlement is the same 121 bytes as every other scheme in the matrix. The right
comparison against real signatures is the marginal in-circuit cost when the batch
proof already exists: the vault proves a single preimage, while a signature scheme
proves a whole lattice or hash verification, which is why it is far cheaper.

The honest catch, and every item is load-bearing:

1. It is only meaningful when a batch proof already exists (a rollup). As a
   standalone authenticator it is more expensive than any signature, because you
   would have to stand up a prover. What it beats is the marginal cost inside a
   proof you are already paying for.
2. The batch proof must be zero-knowledge. The witness k is a long-lived secret,
   and a plain (non-ZK) FRI-based STARK leaks evaluations of its witness, which
   over many transactions leaks the key. A zk-STARK is required, not optional.
3. The commitment should be salted per vault, c = SHA-256(salt, k), or a
   quantum adversary running Grover against all N registered commitments at once
   pays only about 2^(128 - (log2 N)/2), not 2^128. The key k must also be full
   256-bit entropy, since c is public.
4. The settlement layer must enforce per-vault nonce uniqueness and a chain or
   domain identifier in m, and deduplicate on (c, nonce), or a receipt replays.
5. The per-transaction figure is amortized across a batch, and a fully post-
   quantum batch proof is kilobytes, not the 256-byte proof the provers
   advertise, for the reason in Route 4's proof-floor note.
6. Quantum security is in the standard (Q1) model. The superposition-oracle (Q2)
   attacks on HMAC-type constructions (Kaplan et al.) require querying the
   holder's key in quantum superposition, which a user's secret key never
   permits; and since HMAC is not load-bearing here anyway, even a full HMAC
   break would not break authentication.

Because it is Picnic-shaped, the fair comparison set for a standalone scheme is
the hash-based signatures (Picnic, SPHINCS+/SLH-DSA, XMSS, LMS), not only the
lattice signatures verified in a circuit they were not designed for. What this
repo adds is the measured marginal cost inside a general-purpose zkVM, on the same
axis as those signatures, with the precompile engagement asserted at runtime.

### Route 4 (the wall): a receipt that "decodes only with the token"

The most tempting version of the idea, a compact receipt whose validity is
unlocked by the underlying token, is in cryptographer's terms witness encryption.
It exists on paper (Garg, Sahai, Waters 2013), but the general form is reachable
only through indistinguishability obfuscation, which is astronomically far from
practical, and is described in current literature (Campanelli et al., PKC 2024)
as out of reach from standard assumptions, with no post-quantum instantiation.
The narrower relative, signature-based witness encryption (ASIACRYPT 2024, eprint
2024/1477), has the right shape but cannot be both compact and post-quantum at
once. This route is a multi-year theory gamble, not a build. Naming it is the
point: do not bang on this door.

One vocabulary correction that matters: a transaction needs authentication (proof
of authorization), which is what signatures and proofs provide. Encryption hides
a message; it does not prove who authorized it.

## The proof-size floor nobody should misquote

The celebrated "256-byte zk proof on Ethereum" is not post-quantum. SP1 and RISC
Zero prove with an inner STARK (hash-based, post-quantum, but large) and then wrap
it in a Groth16 or PLONK proof over a pairing-friendly curve to get about 256
bytes on chain. That outer wrapper is pairing-based, so a quantum adversary can
forge it. A fully post-quantum pipeline has no 256-byte option.

| Proof system | Proof size | Itself post-quantum? |
|---|---|---|
| Groth16 | about 128 to 256 B | No (pairings, Shor-breakable) |
| PLONK / KZG | about 400 to 900 B | No |
| STARK / FRI | about 4 KB (aggressive) to 40 to 100+ KB, up to 218 to 454 KB for heavy circuits | Yes (hash only) |
| LaBRADOR (lattice) | about 58 KB at 2^20 constraints | Yes (module-SIS) |

A demonstrated fully-post-quantum on-chain proof is about 4 KB, a Winterfell STARK
verified directly on Solana in a 2026 measurement study (eprint 2025/1741); that
4 KB is the proof alone, and the study is a proof of concept, not a production
deployment. So a fully post-quantum batch proof floors at low-single-digit
kilobytes today, roughly 15x to 1000x larger than the non-post-quantum 256-byte
wrapper. STIR/WHIR (smaller
FRI proofs) and lattice recursion (LaBRADOR, LatticeFold) are the fronts
narrowing the gap.

For the cheapest in-circuit verification specifically, the winner is not a NIST
scheme at all: a SNARK-native post-quantum signature (Loquat, CRYPTO 2024, eprint
2024/868) verifies in about 148K R1CS constraints, 3 to 9 times fewer than
SPHINCS+. Among NIST schemes, hash-based is many-hash-calls-heavy and lattice
hits the NTT and non-native modular arithmetic wall, consistent with this repo's
own measurements (routing ML-DSA's SHAKE to a Keccak precompile gives about
1.76x, SLH-DSA's SHA-256 about 5x, and the NTT is the remaining wall).

## What is actually new here, and what is not

Not new: none of the four routes is a first. Aggregation, small signatures, the
Picnic-family hash-based signature the vault lane measures, and witness encryption
all exist in the literature. Claiming a signature that beats a proven lower bound
would be a headline cryptography result, and this memo does not claim one.

New and useful: a single, reproducible, multi-prover measurement of these
approaches on one cost axis, including the vault authenticator, with real cycle
counts, real amortized byte counts, and the honest note that the fully-post-
quantum outer proof cannot be the 256-byte pairing wrapper. That comparison does
not exist in one place, it is exactly what this harness produces, and it is a
credibility and grant wedge rather than a venture claim. The vault lane is the
concrete new data point: a Picnic-family hash-based authenticator, proving a
single SHA-256 preimage, is far cheaper to prove than any lattice or hash
signature in the matrix, and here is what that marginal cost is.

## Honest limitations

- The vault authenticator is a hash-based (Picnic-family) signature whose
  verification is batched in a proof; it is not a standalone signature you hand to
  a verifier, and its low cost is a marginal cost that assumes the batch proof
  already exists. It should never be sold as a drop-in signature.
- The measured lane binds the message with an HMAC, which is not the minimal
  construction, so the numbers are a conservative upper bound on the approach.
- Per-transaction sizes for Routes 2 and 3 are amortized across a batch. The
  fixed per-batch proof cost is real and, if fully post-quantum, is kilobytes.
- Cycle counts are deterministic and machine independent, but RISC Zero and SP1
  cycles are different units (RV32IM vs RV64IM) and never share an axis. Prover
  wall-clock on one pinned x86 machine is the comparable metric and is future
  work.
- Some cited figures are estimates or spec numbers, tagged as such. The Falcon +
  LaBRADOR amortized table is calculator output, not a proof artifact. The
  multivariate maturity picture is unsettled (Rainbow broke; SNOVA was dented).

## Sources

Lower bounds: Boneh, Guan, Zhandry, EUROCRYPT 2023 (eprint 2023/250). Small
signatures: SQIsign v2.0 round-2 spec and SQIsign2D-West (ASIACRYPT 2024); UOV,
MAYO, SNOVA round-2 specs; HAWK (eprint 2022/1155); Beullens, "Breaking Rainbow"
(2022). Aggregation: "Aggregating Falcon Signatures with LaBRADOR" (CRYPTO 2024,
eprint 2024/311) and LaBRADOR (CRYPTO 2023); Chipmunk (CCS 2023); Lemur (eprint
2026/1161); Threshold Raccoon (EUROCRYPT 2024). In-proof verification and proof
floors: "Full L1 On-Chain ZK-STARK + PQC on Solana" (eprint 2025/1741); Loquat
(CRYPTO 2024, eprint 2024/868); RISC Zero SPHINCS+ aggregation (Bitcoin Optech
#412); ETHDILITHIUM / ETHFALCON (zknox). Witness encryption: Garg-Sahai-Waters
(2013); Campanelli et al. (PKC 2024); signature-based witness encryption
(ASIACRYPT 2024, eprint 2024/1477). Hash-based signature from a proof of preimage
knowledge (the vault lane's family): Picnic (NIST PQC), ZKBoo (Giacomelli-Madsen-
Orlandi, USENIX 2016), and the GMW / Fiat-Shamir paradigm; multi-target hashing
defense from SPHINCS+ tweakable hashes; HMAC as a PRF from Bellare (CRYPTO 2006);
Q2 HMAC attack from Kaplan-Leurent-Leverrier-Naya-Plasencia (CRYPTO 2016).
Vault-lane figures: this repository, results/zkvm, July 2026.
