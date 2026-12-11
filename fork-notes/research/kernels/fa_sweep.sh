#!/usr/bin/env bash
# Sweep scalar flash-attention tile params (env knobs from patches/ggml-01-fa-knobs.patch)
# using whisper-bench's encoder pass on the live model (q8_0 turbo, FA on).
#   kernels/fa_sweep.sh "BR BC DSPLIT WG" ...
# Prints the encoder's FLASH_ATTN_EXT GPU time (perf logger) and whisper-bench encode time.
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BENCH=$ROOT/third_party/whisper.cpp/build/bin/whisper-bench
MODEL=${MODEL:-$HOME/.local/share/voxtype/models/ggml-large-v3-turbo-q8_0.bin}

printf "%-22s %12s %12s\n" "Br Bc Dsplit WG" "FA ms" "encode ms"
for cfg in "$@"; do
  read -r br bc ds wg <<<"$cfg"
  env_args=()
  [ "$br" != "-" ] && env_args+=(VK_FA_BR=$br)
  [ "$bc" != "-" ] && env_args+=(VK_FA_BC=$bc)
  [ "$ds" != "-" ] && env_args+=(VK_FA_DSPLIT=$ds)
  [ "$wg" != "-" ] && env_args+=(VK_FA_WG=$wg)
  fa=$(env "${env_args[@]}" GGML_VK_PERF_LOGGER=1 "$BENCH" -m "$MODEL" -t 4 -fa 2>&1 \
       | grep 'FLASH_ATTN_EXT.*q(64,1500' | head -1 | sed -E 's/.*= ([0-9.]+) us.*/\1/')
  enc=$(for i in 1 2 3; do env "${env_args[@]}" "$BENCH" -m "$MODEL" -t 4 -fa 2>&1 \
       | grep 'encode time' | sed -E 's/.*= +([0-9.]+) ms.*/\1/'; done | sort -n | head -1)
  printf "%-22s %12s %12s\n" "$br $bc $ds $wg" "$(awk "BEGIN{printf \"%.1f\", ${fa:-0}/1000}")" "$enc"
done
