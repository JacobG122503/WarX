#!/bin/sh
# The lab scoreboard, this build against the last commit.
#   scripts/lab.sh            every battle, 3 runs each
#   LAB=fort scripts/lab.sh   only battles with "fort" in their name
#   RUNS=5 scripts/lab.sh     5 runs each
# The last commit is built in target/base-tree with this tree's lab
# (src/sim/lab.rs), so both are measured the same way. Results are kept in
# target/lab/{head,now}.tsv.
set -e
cd "$(dirname "$0")/.."
RUNS=${RUNS:-3}
if [ -z "$SKIP_BASE" ]; then
  rm -rf target/base-tree
  git worktree prune
  git worktree add -f --detach target/base-tree HEAD >/dev/null
  cp src/sim/lab.rs target/base-tree/src/sim/lab.rs
  (cd target/base-tree && CARGO_TARGET_DIR=../base-target LAB_RUNS=$RUNS LAB_SAVE=head \
    cargo test --release lab_report -- --ignored --nocapture 2>&1 | grep -E "saved|panicked|error" || true)
  mkdir -p target/lab
  cp target/base-tree/target/lab/head.tsv target/lab/head.tsv 2>/dev/null || true
  git worktree remove --force target/base-tree
fi
LAB_RUNS=$RUNS LAB_SAVE=now LAB_BASE=head cargo test --release lab_report -- --ignored --nocapture 2>&1 \
  | grep -vE "^(running|test |$)|^   [^WRb]"
