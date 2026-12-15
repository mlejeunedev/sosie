#!/usr/bin/env bash
# Downloads the NER model shipped inside the app, at pinned revisions, and
# checks every file. Files already there and correct are kept.
# Usage: fetch-model.sh [directory]   (default: models/xlmr-ner-hrl)
set -euo pipefail
cd "$(dirname "$0")/../../.."
dir="${1:-models/xlmr-ner-hrl}"
mkdir -p "$dir"

hf="https://huggingface.co"
ner="$hf/Davlan/xlm-roberta-base-ner-hrl/resolve/253f557bd8249b8515114cfd7f71974fe5fa4d2f"
# The NER repository has no tokenizer.json: it is the one of its base model.
base="$hf/FacebookAI/xlm-roberta-base/resolve/e73636d4f797dec63c3081bb6ed5c7b0bb3f2089"

sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}

fetch() { # url, file name, sha256
  local out="$dir/$2"
  if [[ -f "$out" && "$(sha256 "$out")" == "$3" ]]; then
    echo "ok       $2"
    return
  fi
  echo "download $2"
  curl -fSL --retry 3 -o "$out.part" "$1"
  if [[ "$(sha256 "$out.part")" != "$3" ]]; then
    rm -f "$out.part"
    echo "wrong checksum: $2" >&2
    exit 1
  fi
  mv "$out.part" "$out"
}

fetch "$ner/config.json" config.json b39f5cdaa31793288077859feb3d4e742b2d5a1226fe3374e97fc0220c02222f
fetch "$ner/model.safetensors" model.safetensors 49530ba99295b5992caafa1f361a658206094d26c74bbe5248cd64a0c4270061
fetch "$base/tokenizer.json" tokenizer.json a898ea75433890f6610f4e470b8ebeb0c21dce5c8dd61f892eb09eb5919d2e2c
