//! Minimal arithmetic in the Dilithium ring R_q = Z_q[x]/(x^256 + 1),
//! q = 8380417 (ML-DSA / FIPS 204), for the NTT verify-don't-compute probe.
//!
//! The probe question: verifying a polynomial product with a Schwartz-Zippel
//! identity check is O(n) work; computing it with an NTT is O(n log n). Does the
//! cheaper-on-paper verify actually cost fewer zkVM cycles, once the soundness
//! tax (a challenge from a field extension) is paid? This crate is the shared,
//! no_std arithmetic so the host and the guest run byte-identical code.
//!
//! Everything here is deliberately simple and testable. Correctness is pinned by
//! the tests: NTT-multiply must equal schoolbook-multiply, and the verifier must
//! accept a true product and reject a tampered one.

#![cfg_attr(not(test), no_std)]

/// The Dilithium modulus, 2^23 - 2^13 + 1.
pub const Q: u32 = 8_380_417;
/// Ring degree.
pub const N: usize = 256;
/// A primitive 512th root of unity mod q (psi^256 == -1). Dilithium's zeta.
pub const PSI: u32 = 1753;

pub type Poly = [u32; N];

#[inline]
pub fn addq(a: u32, b: u32) -> u32 {
    let s = a + b;
    if s >= Q {
        s - Q
    } else {
        s
    }
}

#[inline]
pub fn subq(a: u32, b: u32) -> u32 {
    if a >= b {
        a - b
    } else {
        a + Q - b
    }
}

#[inline]
pub fn mulq(a: u32, b: u32) -> u32 {
    ((a as u64 * b as u64) % Q as u64) as u32
}

/// Exponentiation by squaring, mod q.
pub fn powq(mut a: u32, mut e: u32) -> u32 {
    let mut r = 1u32;
    while e > 0 {
        if e & 1 == 1 {
            r = mulq(r, a);
        }
        a = mulq(a, a);
        e >>= 1;
    }
    r
}

/// Multiplicative inverse via Fermat's little theorem.
#[inline]
pub fn invq(a: u32) -> u32 {
    powq(a, Q - 2)
}

/// Schoolbook negacyclic multiply: c = a * b in Z_q[x]/(x^N + 1). O(n^2), the
/// reference the fast path is checked against.
pub fn schoolbook(a: &Poly, b: &Poly) -> Poly {
    let mut full = [0u64; 2 * N];
    for i in 0..N {
        for j in 0..N {
            full[i + j] = (full[i + j] + a[i] as u64 * b[j] as u64) % Q as u64;
        }
    }
    let mut c = [0u32; N];
    for i in 0..N {
        // x^N == -1, so the high half folds back with a minus sign.
        c[i] = subq(full[i] as u32, full[i + N] as u32);
    }
    c
}

/// In-place radix-2 decimation-in-time NTT over Z_q, cyclic (mod x^N - 1), with
/// the given primitive N-th root of unity. Natural-order input.
fn ntt_cyclic(a: &mut Poly, root: u32) {
    // Bit-reversal permutation.
    let mut j = 0usize;
    for i in 1..N {
        let mut bit = N >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    // Butterfly stages.
    let mut len = 2usize;
    while len <= N {
        let wlen = powq(root, (N / len) as u32);
        let mut i = 0usize;
        while i < N {
            let mut w = 1u32;
            for k in 0..len / 2 {
                let u = a[i + k];
                let v = mulq(a[i + k + len / 2], w);
                a[i + k] = addq(u, v);
                a[i + k + len / 2] = subq(u, v);
                w = mulq(w, wlen);
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Negacyclic multiply via the NTT (the O(n log n) path Dilithium actually uses):
/// pre-scale by psi^i, cyclic-convolve with the N-th root, post-scale by
/// psi^-i and 1/N.
pub fn ntt_multiply(a: &Poly, b: &Poly) -> Poly {
    let omega = mulq(PSI, PSI); // primitive N-th root
    let mut fa = *a;
    let mut fb = *b;
    let mut psipow = 1u32;
    for i in 0..N {
        fa[i] = mulq(fa[i], psipow);
        fb[i] = mulq(fb[i], psipow);
        psipow = mulq(psipow, PSI);
    }
    ntt_cyclic(&mut fa, omega);
    ntt_cyclic(&mut fb, omega);
    let mut fc = [0u32; N];
    for i in 0..N {
        fc[i] = mulq(fa[i], fb[i]);
    }
    ntt_cyclic(&mut fc, invq(omega));
    let ninv = invq(N as u32);
    let psiinv = invq(PSI);
    let mut psipow2 = 1u32;
    for i in 0..N {
        fc[i] = mulq(mulq(fc[i], ninv), psipow2);
        psipow2 = mulq(psipow2, psiinv);
    }
    fc
}

/// Evaluate a polynomial (coefficients low to high) at r, by Horner. O(deg).
pub fn eval(coeffs: &[u32], r: u32) -> u32 {
    let mut acc = 0u32;
    let mut i = coeffs.len();
    while i > 0 {
        i -= 1;
        acc = addq(mulq(acc, r), coeffs[i]);
    }
    acc
}

/// The witness a prover would hint in: the reduced product c (deg < N) and the
/// quotient h (deg <= N-2) such that, as polynomials over Z_q,
///   a * b == c + (x^N + 1) * h.
pub fn product_witness(a: &Poly, b: &Poly) -> (Poly, [u32; N - 1]) {
    // Full product, degree <= 2N-2.
    let mut rem = [0u32; 2 * N - 1];
    for i in 0..N {
        for j in 0..N {
            rem[i + j] = ((rem[i + j] as u64 + a[i] as u64 * b[j] as u64) % Q as u64) as u32;
        }
    }
    // Long-divide by the monic divisor x^N + 1, high degree down.
    let mut h = [0u32; N - 1];
    let mut d = 2 * N - 2;
    while d >= N {
        let coeff = rem[d];
        if coeff != 0 {
            h[d - N] = addq(h[d - N], coeff);
            // subtract coeff * x^{d-N} * (x^N + 1)
            rem[d] = 0;
            rem[d - N] = subq(rem[d - N], coeff);
        }
        d -= 1;
    }
    let mut c = [0u32; N];
    c.copy_from_slice(&rem[0..N]);
    (c, h)
}

/// Verify a * b == c + (x^N + 1) * h at a single challenge r, in the base field.
/// This is the core of "verify, don't compute": O(n) evaluations instead of an
/// O(n log n) transform. Base-field soundness is only ~log2(q) ~= 23 bits per
/// check; a deployed version draws r from a field extension (the soundness tax
/// the probe exists to weigh).
pub fn verify_product(a: &Poly, b: &Poly, c: &Poly, h: &[u32], r: u32) -> bool {
    let ar = eval(a, r);
    let br = eval(b, r);
    let cr = eval(c, r);
    let hr = eval(h, r);
    let rn = powq(r, N as u32);
    let lhs = mulq(ar, br);
    let rhs = addq(cr, mulq(addq(rn, 1), hr));
    lhs == rhs
}

// --- Degree-6 extension field, for the honest soundness measurement ---
//
// A single base-field Schwartz-Zippel check has only ~log2(q/deg) ~= 14-bit
// soundness (the identity has degree <= 2N-2 = 510). Drawing the challenge from
// F_{q^6} instead gives q^6 / 510 ~= 2^129, i.e. ~128-bit soundness in one shot.
// The COST of extension arithmetic is independent of which reduction polynomial
// is used, so the reduction y^6 - EXT_C below is a cost-faithful stand-in; a
// deployment picks a verified-irreducible polynomial (same cost).

/// Extension degree that lifts a single check to ~128-bit soundness.
pub const EXT_K: usize = 6;
const EXT_C: u64 = 2; // reduction: y^6 == EXT_C (cost-faithful placeholder)

pub type Ext = [u32; EXT_K];

#[inline]
pub fn ext_from_base(x: u32) -> Ext {
    let mut e = [0u32; EXT_K];
    e[0] = x;
    e
}

pub fn ext_add(u: &Ext, v: &Ext) -> Ext {
    let mut r = [0u32; EXT_K];
    for i in 0..EXT_K {
        r[i] = addq(u[i], v[i]);
    }
    r
}

/// Schoolbook multiply in F_{q^6} = Z_q[y]/(y^6 - EXT_C).
pub fn ext_mul(u: &Ext, v: &Ext) -> Ext {
    let mut t = [0u64; 2 * EXT_K - 1];
    for i in 0..EXT_K {
        for j in 0..EXT_K {
            t[i + j] = (t[i + j] + u[i] as u64 * v[j] as u64) % Q as u64;
        }
    }
    // Fold y^6 == EXT_C back down.
    let mut d = 2 * EXT_K - 2;
    while d >= EXT_K {
        let hi = t[d];
        t[d] = 0;
        t[d - EXT_K] = (t[d - EXT_K] + hi * EXT_C) % Q as u64;
        d -= 1;
    }
    let mut r = [0u32; EXT_K];
    for i in 0..EXT_K {
        r[i] = t[i] as u32;
    }
    r
}

pub fn ext_pow(base: &Ext, mut e: u32) -> Ext {
    let mut r = ext_from_base(1);
    let mut b = *base;
    while e > 0 {
        if e & 1 == 1 {
            r = ext_mul(&r, &b);
        }
        b = ext_mul(&b, &b);
        e >>= 1;
    }
    r
}

/// Horner evaluation of a base-field polynomial at an extension point.
pub fn ext_eval(coeffs: &[u32], r: &Ext) -> Ext {
    let mut acc = [0u32; EXT_K];
    let mut i = coeffs.len();
    while i > 0 {
        i -= 1;
        acc = ext_add(&ext_mul(&acc, r), &ext_from_base(coeffs[i]));
    }
    acc
}

/// The verify-don't-compute check with the challenge in F_{q^6}: the honest,
/// ~128-bit-soundness version. Same shape as `verify_product`, extension math.
pub fn verify_product_ext(a: &Poly, b: &Poly, c: &Poly, h: &[u32], r: &Ext) -> bool {
    let ar = ext_eval(a, r);
    let br = ext_eval(b, r);
    let cr = ext_eval(c, r);
    let hr = ext_eval(h, r);
    let rn = ext_pow(r, N as u32);
    let lhs = ext_mul(&ar, &br);
    let rhs = ext_add(&cr, &ext_mul(&ext_add(&rn, &ext_from_base(1)), &hr));
    lhs == rhs
}

#[cfg(test)]
mod tests {
    use super::*;

    // A tiny deterministic PRNG so the tests need no dependencies.
    fn lcg(seed: &mut u64) -> u32 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((*seed >> 33) as u32) % Q
    }

    fn rand_poly(seed: &mut u64) -> Poly {
        let mut p = [0u32; N];
        for x in p.iter_mut() {
            *x = lcg(seed);
        }
        p
    }

    #[test]
    fn psi_is_a_512th_root() {
        // psi^256 == -1, psi^512 == 1.
        assert_eq!(powq(PSI, 256), Q - 1);
        assert_eq!(powq(PSI, 512), 1);
    }

    #[test]
    fn ntt_multiply_matches_schoolbook() {
        let mut seed = 0x1234_5678_9abc_def0u64;
        for _ in 0..50 {
            let a = rand_poly(&mut seed);
            let b = rand_poly(&mut seed);
            assert_eq!(ntt_multiply(&a, &b), schoolbook(&a, &b));
        }
    }

    #[test]
    fn witness_reduces_to_the_product() {
        let mut seed = 0xdead_beef_cafe_babeu64;
        for _ in 0..50 {
            let a = rand_poly(&mut seed);
            let b = rand_poly(&mut seed);
            let (c, _h) = product_witness(&a, &b);
            assert_eq!(c, schoolbook(&a, &b));
        }
    }

    #[test]
    fn ext_verify_accepts_truth_and_rejects_lies() {
        let mut seed = 0x5555_aaaa_3333_ccccu64;
        for _ in 0..30 {
            let a = rand_poly(&mut seed);
            let b = rand_poly(&mut seed);
            let (c, h) = product_witness(&a, &b);
            let r: Ext = core::array::from_fn(|_| lcg(&mut seed));
            assert!(verify_product_ext(&a, &b, &c, &h, &r));
            let mut bad = c;
            bad[7] = addq(bad[7], 1);
            assert!(!verify_product_ext(&a, &b, &bad, &h, &r));
        }
    }

    #[test]
    fn verify_accepts_truth_and_rejects_lies() {
        let mut seed = 0x0f0f_0f0f_0f0f_0f0fu64;
        for _ in 0..50 {
            let a = rand_poly(&mut seed);
            let b = rand_poly(&mut seed);
            let (c, h) = product_witness(&a, &b);
            let r = lcg(&mut seed);
            // The identity holds at every r, so a true witness always passes.
            assert!(verify_product(&a, &b, &c, &h, r));
            // Tamper one coefficient of c: the check must fail for all but a
            // negligible fraction of r (here we assert on this specific r; the
            // false-accept probability is ~1/q).
            let mut bad = c;
            bad[7] = addq(bad[7], 1);
            assert!(!verify_product(&a, &b, &bad, &h, r));
        }
    }
}
