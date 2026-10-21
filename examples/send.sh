#!/bin/bash
# Send one JSON command to a running session_driver.py and print the new response lines.
# Usage: examples/send.sh <session-dir> '<json>' [seconds-to-wait=1.5]
# Append (>>), never truncate: the driver tracks its read offset in in.cmd.
set -euo pipefail
dir=$1
n=$(wc -l < "$dir/o.out")
echo "$2" >> "$dir/in.cmd"
sleep "${3:-1.5}"
tail -n +$((n + 1)) "$dir/o.out" | cut -c1-400
