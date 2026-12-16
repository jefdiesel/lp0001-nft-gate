# How to run the LP-0001 performance harness

This covers [docs/REQUIREMENTS-MAP.md](../REQUIREMENTS-MAP.md) rows **31** (proof generation on
consumer hardware) and **32** (on-chain verification cost).

## Guards

- Run proving jobs one at a time on a machine with at least 16 GB RAM and >15 GB free disk space.
- `RISC0_DEV_MODE` and `RISC0_SERVER_PATH` must be unset for real proving; `RISC0_PROVER=local`,
  `RAYON_NUM_THREADS=4`, no `r0vm` on `PATH`.
- The harness refuses to start unless `BENCH_OWNER_OK=1`. It does **not** start a proof by itself:
  it reads the logs produced by `tests/onchain/91-real-proof.sh` and `tests/onchain/T08-consumer.sh`.
- The memory watchdog in `tests/onchain/91-real-proof.sh` (kill above 11 GB or under 15% free)
  stays in force.

## Steps

1. Build the proving CLI: `tests/onchain/90-build-cli-prove.sh`.
2. Run `tests/onchain/91-real-proof.sh`, which writes `real-proof-<UTC>/time.log` and
   `sampler.log`.
3. Run `tests/onchain/T08-consumer.sh` on a local standalone sequencer, recording `Act gas: fee <n>`
   in `T08-consumer/log.txt`.
4. From the repo root:

   ```sh
   BENCH_OWNER_OK=1 bash tests/onchain/BENCH-proof-and-gas.sh
   ```

5. Commit the regenerated `tests/onchain/bench-results.csv` and
   [BENCHMARK-RESULTS.md](BENCHMARK-RESULTS.md) together. Do not edit the measured numbers by hand.

## What is recorded

`bench-results.csv` is append-only, one row per metric: UTC timestamp, requirement row, metric
name, value, unit, source log, and notes. The harness regenerates the markdown table from it.
Proof wall time comes from the `real` line of `time.log`; peak footprint from the sampled
`footprint_kb` maximum; the `Act` cost from the last `fee <n>` in T08's log. If a source is
missing, the harness prints a STOP message and writes no number.
