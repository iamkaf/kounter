#!/bin/sh
# Fail if any of the given binaries needs a newer glibc than the first argument, e.g.
#   packaging/glibc-check.sh 2.39 target/release/kounter
# Weak references (which the Rust standard library uses for newer calls it can do without)
# don't count: the binaries still start on an older glibc.
set -eu
max=$1
shift
status=0
for bin in "$@"; do
    need=$(objdump -T "$bin" | grep -v ' w ' | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)
    if [ "$(printf '%s\n%s\n' "$need" "$max" | sort -V | tail -1)" != "$max" ]; then
        echo "$bin needs glibc $need, newer than $max" >&2
        status=1
    else
        echo "$bin needs glibc $need"
    fi
done
exit $status
