# Project merge rules

## Errors

Preserve upstream error conditions and errno values. Follow nearby Mariposa code for SNAFU source chains, messages, and captured context.

## Observability

Maintain any OQueues or other observability present in the Mariposa.
When upstream moves an operation, carry the Mariposa's OQueue reporting to the corresponding point.

## Identifiers, names, and ordering

For a collision introduced by the merge, prefer upstream identifiers and renumber only the necessary Mariposa additions.
Check consumers of numeric or positional identifiers, including literal configuration and boot arguments.
Preserve existing defaults and unsupported combinations unless the maintainer explicitly changes the layout.

Compose independent renames. Where the Mariposa changes an image's organization and upstream renames the image, apply both edits.
For example, an upstream rename from `asterinas/nix` to `asterinas/prebuilt-nix-packages` yields `ldosproject/prebuilt-nix-packages` under the Mariposa's Docker Hub organization.
Check the corresponding build, publish, and use sites.

Preserve entries contributed by either parent.
Follow the list's existing order, including positional dependencies, struct field order, or alphabetical order.
In an unordered list, place Mariposa additions after upstream entries.

## Regeneratable files and automatic formatting

Do not merge any changes in files that can be regenerated, such as Cargo.lock.
Instead, regenerate them after doing any other merges that may affect them, for example, after changing Cargo.toml, do a build to trigger regeneration of Cargo.lock.

Use `make format` to fix formatting instead of trying to merge or correct formatting manually.

