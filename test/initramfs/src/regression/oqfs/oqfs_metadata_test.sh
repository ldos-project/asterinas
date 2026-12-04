#!/bin/sh

# SPDX-License-Identifier: MPL-2.0

set -e

metadata=$(cat /oqueues/oqfs_test/metadata/metadata.yaml)
module=aster_core::oqfs_test
message_type=$module::MetadataMessage
projection_type=${message_type}DefaultProjection
value_type=$module::MetadataValue

expect_entries() {
    section=$1
    contents=$2
    shift 2
    for entry do
        if ! printf '%s\n' "$contents" | grep -Fq -- "$entry"; then
            printf 'oqfs metadata test: missing %s in %s\n' "$entry" "$section" >&2
            exit 1
        fi
    done
}

type_metadata() {
    printf '%s\n' "$metadata" | awk -v type="$1" '
        /^[^ ]/ { in_type = 0 }
        /^  [^ ]/ { in_type = ($1 == "\"" type "\":") }
        in_type { print }
    '
}

expect_entries metadata.yaml "$metadata" \
    'name: "oqfs_test.metadata"' 'oqueues:' '- "oqfs_test.metadata"' \
    "type_name: \"$projection_type\"" "source_type_name: \"$message_type\"" \
    'types:' '"u32":'

expect_entries "$message_type" "$(type_metadata "$message_type")" \
    'docs: "A message exported' 'visibility: "pub(super)"' \
    "default_projection: \"$projection_type\"" \
    'fields:' '"result":' "type: \"$value_type\"" 'docs: "The result carried'

expect_entries "$projection_type" "$(type_metadata "$projection_type")" \
    'fields:' '"result":' "type: \"$value_type\"" 'docs: "The result carried'

expect_entries "$value_type" "$(type_metadata "$value_type")" \
    'docs: "A result reachable' "default_projection: \"$value_type\"" \
    'cases:' '"Reading":' 'docs: "A reading' 'fields:' \
    '"value":' 'type: "u32"' 'docs: "The measured value' \
    'aliases:' "\"$module::MetadataResult\":" "type: \"$value_type\"" 'docs: "An alias'

echo "oqfs metadata test passed"
