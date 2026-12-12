#!/usr/bin/env bash
# Large-file SLA smoke (docs/性能基准.md). Requires PHOTONIX_SPIKE_LARGE=1.
set -euo pipefail

export PHOTONIX_SPIKE_LARGE=1
export PHOTONIX_BENCH_LARGE=1
export PHOTONIX_GPUI_SLA=1
export CI=true
# Isolate Criterion so rust-cache / leftover target/criterion baselines
# cannot fail the job on relative "Performance has regressed".
export CRITERION_HOME="${TMPDIR:-/tmp}/photonix-criterion-$$"
mkdir -p "$CRITERION_HOME"

echo "Running 100MB editor viewport RSS SLA..."
cargo test -p photonix-app --release --test sla_acceptance spike_large_editor_viewport_rss_under_2x -- --nocapture --test-threads=1

echo "Running 100MB chunked load SLA tests..."
cargo test -p photonix-app --release --test sla_acceptance spike_large_100mb -- --nocapture --test-threads=1

echo "Running 100MB replace_all undo SLA..."
cargo test -p photonix-app --release --test sla_acceptance replace_all_100mb_undo -- --nocapture --test-threads=1

echo "Running short-line 100MB RSS SLA..."
cargo test -p photonix-app --release --test sla_acceptance spike_large_100mb_short_lines -- --nocapture --test-threads=1

echo "Running GPUI cold-start + viewport shape SLA (proxy)..."
cargo test -p photonix-app --release --test sla_acceptance gpui_cold_start_proxy gpui_viewport_shape_60_frames_proxy -- --nocapture

echo "Running 100MB bench proxy..."
out="bench-large.txt"
cargo bench -p photonix-app --bench editor_hotpath -- buffer_load_chunked_100mb --sample-size 10 2>&1 | tee "$out"

limit_ns=5000000000
line=$(grep -A2 '^buffer_load_chunked_100mb$' "$out" | grep 'time:' | head -1 || true)
if [[ -z "$line" ]]; then
  echo "::error::buffer_load_chunked_100mb — no Criterion timing line in $out"
  exit 1
fi
inner=$(echo "$line" | sed -n 's/.*\[\([^]]*\)\].*/\1/p')
if [[ "$inner" == *","* ]]; then
  mid=$(echo "$inner" | awk -F',' '{gsub(/^ +| +$/,"",$2); print $2}')
else
  mid=$(echo "$inner" | awk '{print $3, $4}')
fi
read -r value unit <<<"$mid"
case "$unit" in
  ns) ns=${value%.*} ;;
  µs|us) ns=$(awk "BEGIN {printf \"%.0f\", $value * 1000}") ;;
  ms) ns=$(awk "BEGIN {printf \"%.0f\", $value * 1000000}") ;;
  s) ns=$(awk "BEGIN {printf \"%.0f\", $value * 1000000000}") ;;
  *)
    echo "::error::buffer_load_chunked_100mb — unknown time unit: $unit"
    exit 1
    ;;
esac
if (( ns > limit_ns )); then
  echo "::error::buffer_load_chunked_100mb median ${mid} exceeds ceiling (5s)"
  exit 1
fi
echo "buffer_load_chunked_100mb: ${mid} (ceiling 5s) OK"