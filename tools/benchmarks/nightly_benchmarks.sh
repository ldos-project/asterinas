#!/bin/bash

# SPDX-License-Identifier: MPL-2.0

# Nightly benchmark run: update main, run the suite, publish the results.
#
# Intended to be driven by cron, which starts in $HOME with a minimal PATH, so
# this resolves its own directory and extends PATH:
#
#   0 5 * * * flock -n /tmp/nightly_benchmarks.lock $HOME/asterinas/tools/benchmarks/nightly_benchmarks.sh >> $HOME/bench-nightly.log 2>&1

set -e

# Paths for act and other dependencies
export PATH="$HOME/.nix-profile/bin:$HOME/.local/bin:/usr/local/bin:$PATH"

cd "$(dirname "$(readlink -f "$0")")/../.."

echo "=== $(date -Is) nightly benchmark run starting in $PWD"

BRANCH="${BENCH_BRANCH:-main}"
git checkout --quiet "$BRANCH"
git pull --ff-only --quiet origin "$BRANCH"
echo "=== $BRANCH at $(git rev-parse --short HEAD)"

# Force disk and initramfs image rebuilds
docker run --rm \
    -v "$PWD":/root/asterinas -w /root/asterinas \
    "ldosproject/asterinas:$(cat DOCKER_IMAGE_VERSION)" \
    make -C test/initramfs clean

tools/benchmarks/run_benchmarks.sh

tools/benchmarks/upload_benchmarks.sh

echo "=== $(date -Is) nightly benchmark run finished"
