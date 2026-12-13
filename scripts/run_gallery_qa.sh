#!/usr/bin/env bash
# The normal chart tests render every 2D reference and check 3D packets. This
# adds real window input and GPU readback. The 3D window check needs hardware.
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
mkdir -p "${CARGO_TARGET_DIR:-target}"
packet_dir=$(mktemp -d "${CARGO_TARGET_DIR:-target}/chart-qa.XXXXXXXX")
export FISSION_CHART_PACKETS="$PWD/$packet_dir"
if [[ "$packet_dir" = /* ]]; then export FISSION_CHART_PACKETS="$packet_dir"; fi
echo "3D payloads and rendered captures: $FISSION_CHART_PACKETS"
cargo test --locked -p chart-gallery --lib -- --test-threads=1 --nocapture
cargo test --locked -p fission-shell-winit --features three-d --lib \
  surface_blitter::tests::scene3d:: -- --include-ignored --test-threads=1 --nocapture
args=(--ignored --test-threads=1 --nocapture)
if [[ "${FISSION_UPDATE_CHART_DOCS:-0}" != 1 ]]; then
  args+=(--skip generate_real_chart_doc_screenshots)
fi
if [[ "${FISSION_QA_HARDWARE_3D:-0}" != 1 ]]; then
  echo "Hardware 3D capture not requested. Set FISSION_QA_HARDWARE_3D=1 on a GPU host."
  args+=(--skip hardware_3d)
fi
cargo test --locked -p chart-gallery --test live_e2e -- "${args[@]}"
cargo test --locked -p chart-gallery --test reference_images
