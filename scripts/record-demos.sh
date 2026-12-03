#!/bin/sh
set -e
exec python3 "$(dirname "$0")/build_demos.py" "$@"
