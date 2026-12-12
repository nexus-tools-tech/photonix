#!/usr/bin/env bash
# Phase 0 automated proxy suite — fills docs/性能基准.md「自动化代理」列（手工 UI 列仍需真人填写）。
set -euo pipefail

export PHOTONIX_GPUI_SLA=1

sla_tests=(
  first_screen_preview_within_300ms
  gpui_cold_start_proxy_under_400ms
  viewport_prepaint_proxy_60_frames
  keystroke_cpu_work_within_budget
  gpui_viewport_shape_60_frames_proxy_under_budget
  ai_rewrite_empty_selection_zero_materialization_and_capped
  editor_buffer_search_path_zero_materializations
  maintenance_mux_idle_cpu_near_zero
)

echo "Phase 0 SLA proxy — release sla_acceptance subset..."
for name in "${sla_tests[@]}"; do
  echo "  -> $name"
  cargo test -p photonix-app --release --test sla_acceptance "$name" -- --nocapture --test-threads=1
done

echo "Phase 0 gate matrix unit tests..."
cargo test -p photonix-app --release --lib large_gate_matrix -- --nocapture
cargo test -p photonix-app --release --lib sidebar_preview_override -- --nocapture

echo "Phase 0 SLA proxy passed."
