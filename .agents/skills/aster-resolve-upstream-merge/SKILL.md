---
name: aster-resolve-upstream-merge
description: Resolve conflicts resulting from Asterinas upstream merges and review the results.
---

# Repair an upstream sync

**Make an exact merge.**
Preserve the combined upstream and Mariposa (fork) changes, including each side's features, bugs, and limitations.
Fix only failures introduced by combining the parents. Do not fix inherited bugs or add functionality during the merge.

**Minimize the diff.**
Reuse the parents' code verbatim wherever it already expresses the combined behavior.
Edit only the lines needed to reconcile the changes.
Do not include incidental moves, renames, refactors, formatting, and comment edits, even when they would improve the code.

## Resolve against both parents

1. Start at the user's marge commit and retain existing resolutions.
   Identify the Mariposa parent, upstream parent, and common ancestor of the actual merge.
   Search file contents for literal diff3 markers even when version control reports a resolved tree.
2. For an overlapping change, compare each parent with the ancestor to see what each side intentionally changed.
   Inspect relevant commits, callers, configuration, and existing tests when a hunk alone cannot establish behavior.
   Apply the [project merge rules](merge-rules.md).
3. **Prefer upstream where the parents differ.** When either implementation preserves the combined behavior, use upstream's code, names, structure, and ordering.
   Adapt Mariposa's additions in place, keeping only the differences its behavior requires.
4. If the contracts conflict, identify the affected caller, the observable difference, and the choice the maintainer needs to make.
   Continue independent repairs.
5. Run `make format` to fix formatting issues introduced during the merge.
   Run `make check` and `make check BASELINE_ASTERINAS=1` to verify that code compiles after the merge.

## Verify, improve, and record

For each repair hunk, identify the parent change or explicit maintainer decision that requires it.
When a configuration fails, check whether it already failed on the relevant parent before changing code to make it pass.

Review the diff against the original merge commit for unnecessary code movement or reordering changes.
Restore the original placement of existing code wherever doing so preserves the combined behavior and reduces the overall diff.
Verify that the reduced diff preserves behavior.

Cover baseline and Mariposa when both are affected.
Carry forward tests from either parent and adapt them only where the merge requires it.
Do not include new test cases and ad hoc verification scripts in the repair.

Report significant choices with source locations, checks run, and any remaining blocker.
Flag inherited bugs separately and offer a follow-up report when useful.

The commit message of the conflict resolution commit should include a bulleted list of conflict resolutions required.
Be very concise; no more than one sentence per conflict resolution.

## Final merge review

After reporting the repairs, ask the user when to run the full review, unless they have already specified a time.
If they want to edit first, wait until they say the merge is ready.

At the requested time, review the current merged tree, including the user's edits.
Compare the paths changed by either parent since their common ancestor with the merged result, including paths that merged cleanly.
Report any dropped parent changes or additions unexplained by either parent or a maintainer decision.

In addition, check for any upstream change that might result in supply chain dependencies on the upstream asterinas team.
For example, a download from a URL they may control, or a use of a nix package they publish.
