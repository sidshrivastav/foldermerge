#!/usr/bin/env bash
# Run the Linux CLI benchmark suite from any working directory.
set -euo pipefail
script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
exec python3 "${script_dir}/benchmark.py" "$@"
