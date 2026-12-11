#!/bin/bash
# Fails when SQL runs outside crates/db. All SQL lives in terra-db (plan 27).
# Lists every `sqlx::query`, `sqlx::query_as` and `sqlx::query_scalar` (and the
# `!` macro forms) found in a Rust file under crates/ other than crates/db.
# Integration-test fixtures under crates/*/tests/ are exempt.
set -u
cd "$(dirname "$0")/.."
hits=$(grep -rnE 'sqlx::(query|query_as|query_scalar)(::<|!|\()' crates \
    --include='*.rs' --exclude-dir=db --exclude-dir=target --exclude-dir=tests 2>/dev/null || true)
if [ -n "$hits" ]; then
    echo "SQL outside crates/db (move it into terra-db):" >&2
    echo "$hits" >&2
    exit 1
fi
echo "no SQL outside crates/db"
