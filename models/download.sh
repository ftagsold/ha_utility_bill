#!/bin/sh
# Text recognition PP-OCRv6 medium by PaddlePaddle (Apache 2.0), pinned by commit and checksum.
set -eu
cd "$(dirname "$0")"
curl -sSLf --retry 4 -o rec.onnx https://huggingface.co/PaddlePaddle/PP-OCRv6_medium_rec_onnx/resolve/50c7eacafc52fa7bcf4194e8cd08e46f8558504b/inference.onnx
if command -v shasum >/dev/null; then sum="shasum -a 256"; else sum=sha256sum; fi
echo "9c09abf0957f7968c7586464b7397b84ad2387a0497a351af40e9acc71b673ba  rec.onnx" | $sum -c -
