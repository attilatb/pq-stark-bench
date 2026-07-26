import payload from "./generated/results.json";

export type Family = "classical" | "lattice" | "hash";

export interface ResultRow {
  scheme: string;
  family: Family;
  standard: string;
  implementation: string;
  operation: "keygen" | "sign" | "verify" | "prove_batch";
  batch_size: number;
  median_ns: number;
  p95_ns: number;
  iterations: number;
  min_ns?: number;
  max_ns?: number;
  mean_ns?: number;
  warmup_iterations?: number;
  sig_bytes: number;
  pubkey_bytes: number;
  proof_bytes: number | null;
  prover_cycles: number | null;
  peak_ram_mb: number | null;
  prover?: string;
  prover_version?: string;
}

export interface TxSizeRow {
  scheme: string;
  model: "pubkey_in_tx" | "address_only" | "rollup_witness_only";
  on_chain_bytes: number;
  witness_bytes: number;
  total_bytes: number;
}

export interface Environment {
  cpu: string;
  cores: number;
  ram_gb: number;
  os: string;
  arch: string;
  rustc: string;
  target: string;
  hardware_class: string;
  library_versions: Record<string, string>;
  is_ci: boolean;
  frequency_pinned: boolean;
}

export interface ResultsFile {
  run_id: string;
  kind: "native" | "zkvm";
  schema_version: number;
  generated_at: string;
  environment: Environment;
  tx_sizes?: TxSizeRow[];
  results: ResultRow[];
  _file: string;
}

// ---- zkVM (in-circuit) results ----

export interface ZkvmScheme {
  name: string;
  family: Family;
  spec: string;
  crate_name: string;
  crate_version: string;
  hash_primitive: string;
  conformant: boolean;
  prerelease: boolean;
}

export interface ZkvmProver {
  name: string;
  version: string;
  isa: string;
  backend: string;
  proof_mode: string;
  security_bits: { value: number | null; kind: string; source: string };
  segment_limit_po2: number | null;
  precompiles_used: string[];
  precompile_assert_passed: boolean;
}

export interface ZkvmCost {
  cycles: number | null;
  cycles_source: string | null;
  total_cycles: number | null;
  prove_ms: number | null;
  peak_ram_mb: number | null;
  proof_bytes: number | null;
  verify_ms: number | null;
}

export interface ZkvmWorkload {
  scheme: ZkvmScheme;
  prover: ZkvmProver;
  batch: { n: number; topology: string; arity: number | null };
  cost: ZkvmCost;
  status: string;
  abort_reason: string | null;
  caveats: string[];
}

export interface ZkvmResultsFile {
  run_id: string;
  kind: string;
  schema_version: number;
  generated_at: string;
  environment: Environment;
  toolchain: Record<string, string>;
  workloads: ZkvmWorkload[];
  _file: string;
}

interface Payload {
  collected_at: string;
  native: ResultsFile[];
  zkvm: ZkvmResultsFile[];
}

const data = payload as unknown as Payload;

export const collectedAt = data.collected_at;
export const nativeRuns = data.native ?? [];
export const zkvmRuns = data.zkvm ?? [];

/** All zkVM workloads across every run, flattened, newest run first. */
export function allZkvmWorkloads(): Array<{
  run: ZkvmResultsFile;
  workload: ZkvmWorkload;
}> {
  return [...zkvmRuns]
    .sort((a, b) => (a.generated_at < b.generated_at ? 1 : -1))
    .flatMap((run) => run.workloads.map((workload) => ({ run, workload })));
}

export interface PrecompileGain {
  prover: string;
  isa: string;
  scheme: string;
  precompile: string;
  stockCycles: number;
  accelCycles: number;
  speedup: number;
  assertPassed: boolean;
}

/**
 * Matched stock-vs-accelerated pairs at N=1: a scheme named "X" and its
 * accelerated sibling "X-accel" on the same prover. This is the measured value
 * of turning a precompile on, which is the whole product thesis.
 */
export function precompileGains(): PrecompileGain[] {
  const rows = allZkvmWorkloads().filter(
    (r) => r.workload.batch.n === 1 && r.workload.cost.cycles !== null
  );
  const byKey = new Map<string, number>();
  const meta = new Map<string, { isa: string; precompile: string; assertPassed: boolean }>();
  for (const { workload: w } of rows) {
    const key = `${w.prover.name}::${w.scheme.name}`;
    if (!byKey.has(key)) byKey.set(key, w.cost.cycles as number);
    if (w.prover.precompiles_used.length > 0) {
      meta.set(key, {
        isa: w.prover.isa,
        precompile: w.prover.precompiles_used.join(", "),
        assertPassed: w.prover.precompile_assert_passed,
      });
    }
  }

  const gains: PrecompileGain[] = [];
  for (const [key, accelCycles] of byKey) {
    if (!key.includes("-accel")) continue;
    const [prover, accelScheme] = key.split("::");
    const stockScheme = accelScheme.replace(/-accel$/, "");
    const stockCycles = byKey.get(`${prover}::${stockScheme}`);
    const m = meta.get(key);
    if (stockCycles === undefined || !m) continue;
    gains.push({
      prover,
      isa: m.isa,
      scheme: stockScheme,
      precompile: m.precompile,
      stockCycles,
      accelCycles,
      speedup: Math.round((stockCycles / accelCycles) * 100) / 100,
      assertPassed: m.assertPassed,
    });
  }
  return gains.sort((a, b) => b.speedup - a.speedup);
}

export interface VaultComparison {
  prover: string;
  isa: string;
  vaultCycles: number;
  cheapestSig: string;
  cheapestSigCycles: number;
  /** How many times cheaper the vault authenticator is than the cheapest
   * signature on the same prover. */
  ratio: number;
  /** The minimal vault (no HMAC) cycles and its ratio, when measured. This is
   * the floor of the construction. */
  minCycles?: number;
  minRatio?: number;
}

/**
 * The vault-MAC authenticator versus the cheapest stock signature, per prover,
 * at N=1. Derived from the measured data, never hardcoded, so the callout on the
 * dashboard cannot drift from the numbers in the result files. Compares against
 * stock signatures only (accelerated and vault rows are excluded from the
 * "cheapest signature" search) so it is a like-for-like stock comparison.
 */
export function vaultVsCheapestSignature(): VaultComparison[] {
  const rows = allZkvmWorkloads().filter(
    (r) => r.workload.batch.n === 1 && r.workload.cost.cycles !== null
  );
  const byProver = new Map<
    string,
    {
      isa: string;
      vault?: number;
      vaultMin?: number;
      sigs: Array<{ name: string; cycles: number }>;
    }
  >();
  for (const { workload: w } of rows) {
    const entry = byProver.get(w.prover.name) ?? { isa: w.prover.isa, sigs: [] };
    if (w.scheme.name === "vault-mac") {
      entry.vault = w.cost.cycles as number;
    } else if (w.scheme.name === "vault-min") {
      entry.vaultMin = w.cost.cycles as number;
    } else if (
      !w.scheme.name.includes("vault") &&
      !w.scheme.name.includes("-accel")
    ) {
      entry.sigs.push({ name: w.scheme.name, cycles: w.cost.cycles as number });
    }
    byProver.set(w.prover.name, entry);
  }
  const out: VaultComparison[] = [];
  for (const [prover, v] of byProver) {
    if (v.vault === undefined || v.sigs.length === 0) continue;
    const cheapest = v.sigs.reduce((a, b) => (b.cycles < a.cycles ? b : a));
    out.push({
      prover,
      isa: v.isa,
      vaultCycles: v.vault,
      cheapestSig: cheapest.name,
      cheapestSigCycles: cheapest.cycles,
      ratio: Math.round((cheapest.cycles / v.vault) * 10) / 10,
      minCycles: v.vaultMin,
      minRatio:
        v.vaultMin !== undefined
          ? Math.round((cheapest.cycles / v.vaultMin) * 10) / 10
          : undefined,
    });
  }
  return out.sort((a, b) => (a.prover < b.prover ? -1 : 1));
}

export interface BatchPoint {
  n: number;
  cycles: number;
  cyclesPerSig: number;
}

/**
 * Batch-size series per (prover, scheme): cycles and cycles-per-signature at
 * each measured N. Only schemes with more than one batch size appear. Used for
 * the amortization chart, which shows per-signature cost is roughly flat.
 */
export function batchSeries(): Array<{
  prover: string;
  isa: string;
  scheme: string;
  family: Family;
  points: BatchPoint[];
}> {
  const groups = new Map<
    string,
    { prover: string; isa: string; scheme: string; family: Family; byN: Map<number, number> }
  >();

  for (const { workload: w } of allZkvmWorkloads()) {
    if (w.cost.cycles === null) continue;
    const key = `${w.prover.name}::${w.scheme.name}`;
    if (!groups.has(key)) {
      groups.set(key, {
        prover: w.prover.name,
        isa: w.prover.isa,
        scheme: w.scheme.name,
        family: w.scheme.family,
        byN: new Map(),
      });
    }
    // Keep the first (newest) value seen for each N.
    const g = groups.get(key)!;
    if (!g.byN.has(w.batch.n)) g.byN.set(w.batch.n, w.cost.cycles);
  }

  return Array.from(groups.values())
    .map((g) => ({
      prover: g.prover,
      isa: g.isa,
      scheme: g.scheme,
      family: g.family,
      points: Array.from(g.byN.entries())
        .map(([n, cycles]) => ({ n, cycles, cyclesPerSig: Math.round(cycles / n) }))
        .sort((a, b) => a.n - b.n),
    }))
    .filter((s) => s.points.length > 1);
}

/** The most recent native run, or null when nothing has been measured yet. */
export function latestNativeRun(): ResultsFile | null {
  if (nativeRuns.length === 0) return null;
  return [...nativeRuns].sort((a, b) =>
    a.generated_at < b.generated_at ? 1 : -1
  )[0];
}

/**
 * Scheme metadata for schemes we intend to measure.
 *
 * `measured` is derived from the data, never hardcoded, so a scheme only shows
 * numbers once a real run has produced them.
 *
 * Sizes here are the specification figures used to explain why signature size
 * stops mattering under validity-proof settlement. Any size shown next to a
 * timing comes from the measured run instead.
 */
export interface SchemeSpec {
  scheme: string;
  label: string;
  family: Family;
  standard: string;
  specSigBytes: number;
  specPubkeyBytes: number;
  note?: string;
}

export const SCHEME_SPECS: SchemeSpec[] = [
  {
    scheme: "ecdsa-secp256k1",
    label: "ECDSA secp256k1",
    family: "classical",
    standard: "Classical. Not post-quantum.",
    specSigBytes: 64,
    specPubkeyBytes: 33,
    note: "What Bitcoin and Ethereum use today.",
  },
  {
    scheme: "ed25519",
    label: "Ed25519",
    family: "classical",
    standard: "RFC 8032. Classical, not post-quantum.",
    specSigBytes: 64,
    specPubkeyBytes: 32,
    note: "Modern classical baseline.",
  },
  {
    scheme: "falcon-512",
    label: "Falcon-512 (FN-DSA)",
    family: "lattice",
    standard: "NIST selected. FIPS 206 not published.",
    specSigBytes: 666,
    specPubkeyBytes: 897,
    note: "Smallest standardized post-quantum signature. Verification is integer only, which is why it can be verified inside a zkVM guest.",
  },
  {
    scheme: "ml-dsa-44",
    label: "ML-DSA-44",
    family: "lattice",
    standard: "NIST FIPS 204.",
    specSigBytes: 2420,
    specPubkeyBytes: 1312,
    note: "The default post-quantum signature standard.",
  },
  {
    scheme: "slh-dsa-sha2-128s",
    label: "SLH-DSA-SHA2-128s",
    family: "hash",
    standard: "NIST FIPS 205.",
    specSigBytes: 7856,
    specPubkeyBytes: 32,
    note: "Hash based and conservative. Small keys, large signatures, slow signing.",
  },
  {
    scheme: "slh-dsa-sha2-128f",
    label: "SLH-DSA-SHA2-128f",
    family: "hash",
    standard: "NIST FIPS 205.",
    specSigBytes: 17088,
    specPubkeyBytes: 32,
    note: "Fast-signing variant. Largest signature in the matrix.",
  },
];

/** Rows from the latest native run, keyed by scheme and operation. */
export function nativeRow(
  scheme: string,
  operation: ResultRow["operation"]
): ResultRow | null {
  const run = latestNativeRun();
  if (!run) return null;
  return (
    run.results.find((r) => r.scheme === scheme && r.operation === operation) ??
    null
  );
}

export function hasNativeData(scheme: string): boolean {
  return nativeRow(scheme, "verify") !== null;
}

export const FAMILY_COLOR: Record<Family, string> = {
  classical: "var(--color-accent)",
  lattice: "var(--color-pq)",
  hash: "var(--color-hash)",
};

export function formatNs(ns: number | null | undefined): string {
  if (ns === null || ns === undefined) return "not yet measured";
  if (ns < 1000) return `${ns} ns`;
  if (ns < 1_000_000) return `${(ns / 1000).toFixed(2)} us`;
  return `${(ns / 1_000_000).toFixed(2)} ms`;
}

export function formatBytes(b: number): string {
  if (b < 1024) return `${b} B`;
  return `${(b / 1024).toFixed(2)} KiB`;
}
