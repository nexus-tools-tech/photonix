#!/usr/bin/env bash
# Fail CI when Criterion reports regression or exceeds SLA ceilings (docs/性能基准.md).
# `viewport_prepaint_cpu_*` / `scroll_60_frames_prepaint_proxy_*` are CPU/shape_line proxies — not GPUI compositor 60fps.
set -euo pipefail

# Median ceilings in nanoseconds (1.25× documented Windows release baselines).
declare -A CEILING_NS=(
  ["buffer_offset_to_line_col_100k"]=3500000
  ["buffer_line_len_chars_100k"]=3500000
  ["buffer_line_access_100k"]=3000000
  # Phase K2 (plan Kate §3.3): UTF-16 deep random access. Measured split on
  # the reference machine (Windows release): char→utf16 ≈3.5µs/op,
  # utf16→line ≈3.0µs/op — the mixed forward/inverse bench median lands
  # ≈5µs. The plan's 2µs P95 stretch anchor stays documented in
  # 性能基准.md as pending real-machine re-measurement; CI guards regression
  # against the recorded baseline instead.
  ["utf16_deep_random_access"]=8000
  ["paste_multiline_100k_lines"]=10000000
  ["viewport_line_len_100k"]=8000000
  ["offset_to_line_col_mid_100k"]=8000000
  ["keystroke_insert_100k_lines"]=8000000
  ["keystroke_insert_mid_100k_lines"]=8000000
  ["keystroke_100k_lines_buffer_hotpath"]=8000000
  ["keystroke_100k_lines_end_to_end"]=8000000
  ["viewport_prepaint_cpu_100k"]=8000000
  # Phase K1 (plan Kate §3.1): hot-cache scroll frame proxy ≤2ms.
  ["scroll_hot_cache_100k_lines"]=2000000
  # Phase K3 (plan Kate §3.2): styled-through second pass — latency pin (the
  # zero-parse contract is asserted in photonix-syntax unit tests).
  ["highlight_second_pass_zero_reparse"]=2000000
  # Phase K4.1 cold-shape miss-path proxy for a ~1KB line.
  ["shape_cold_line_1kb"]=400000
  ["scroll_60_frames_prepaint_proxy_100k"]=500000000
  ["buffer_load_chunked_1mb"]=500000000
  ["buffer_load_chunked_10mb"]=3000000000
  ["buffer_load_chunked_100mb"]=5000000000
  ["app_prepare_startup"]=500000000
)

parse_median_ns() {
  local bench=$1 file=$2
  local limit=${CEILING_NS[$bench]:-}
  [[ -z "$limit" ]] && return 0
  local line
  line=$(grep -A2 "^${bench}$" "$file" | grep 'time:' | head -1 || true)
  if [[ -z "$line" ]]; then
    echo "::error::${bench} — no Criterion timing line in $file"
    return 1
  fi
  local inner mid
  inner=$(echo "$line" | sed -n 's/.*\[\([^]]*\)\].*/\1/p')
  if [[ -z "$inner" ]]; then
    echo "::error::${bench} — no [low mid high] in: $line"
    return 1
  fi
  # Criterion prints "[1.20 s 1.28 s 1.37 s]" or "[1.20 s, 1.28 s, 1.37 s]".
  if [[ "$inner" == *","* ]]; then
    mid=$(echo "$inner" | awk -F',' '{gsub(/^ +| +$/,"",$2); print $2}')
  else
    mid=$(echo "$inner" | awk '{print $3, $4}')
  fi
  if [[ -z "$mid" ]]; then
    echo "::error::${bench} — failed to parse median from: $line"
    return 1
  fi
  local value unit
  read -r value unit <<<"$mid"
  local ns
  case "$unit" in
    ns) ns=${value%.*} ;;
    µs|us) ns=$(awk "BEGIN {printf \"%.0f\", $value * 1000}") ;;
    ms) ns=$(awk "BEGIN {printf \"%.0f\", $value * 1000000}") ;;
    s) ns=$(awk "BEGIN {printf \"%.0f\", $value * 1000000000}") ;;
    *)
      echo "::error::${bench} — unknown time unit: $unit"
      return 1
      ;;
  esac
  if (( ns > limit )); then
    echo "::error::${bench} median ${mid} exceeds ceiling ($(( limit / 1000000 ))ms)"
    return 1
  fi
  echo "${bench}: ${mid} (ceiling $(( limit / 1000000 ))ms) OK"
}

# Isolate Criterion from rust-cache / leftover target/criterion. CI
# gates on absolute SLA ceilings below, not relative change vs last run.
export CRITERION_HOME="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/photonix-criterion-$$"
mkdir -p "$CRITERION_HOME"

failed=0
for pkg in photonix-core photonix-app; do
  out="bench-${pkg}.txt"
  cargo bench -p "$pkg" 2>&1 | tee "$out"
  if [[ "$pkg" == "photonix-core" ]]; then
    for bench in buffer_offset_to_line_col_100k buffer_line_len_chars_100k buffer_line_access_100k paste_multiline_100k_lines utf16_deep_random_access; do
      parse_median_ns "$bench" "$out" || failed=1
    done
  fi
  if [[ "$pkg" == "photonix-app" ]]; then
    benches=(
      viewport_line_len_100k offset_to_line_col_mid_100k
      keystroke_insert_100k_lines keystroke_insert_mid_100k_lines
      keystroke_100k_lines_buffer_hotpath keystroke_100k_lines_end_to_end
      viewport_prepaint_cpu_100k
      scroll_hot_cache_100k_lines
      highlight_second_pass_zero_reparse
      shape_cold_line_1kb
      scroll_60_frames_prepaint_proxy_100k
      buffer_load_chunked_1mb buffer_load_chunked_10mb
      app_prepare_startup
    )
    if [[ "${PHOTONIX_BENCH_LARGE:-}" == "1" ]]; then
      benches+=(buffer_load_chunked_100mb)
    fi
    for bench in "${benches[@]}"; do
      parse_median_ns "$bench" "$out" || failed=1
    done
  fi
done
exit "$failed"
