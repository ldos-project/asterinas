#!/bin/sh

# SPDX-License-Identifier: MPL-2.0

set -e

./oqfs_produce_consume_test
./oqfs_strong_observe_test
sh ./oqfs_metadata_test.sh
