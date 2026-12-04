#!/usr/bin/env bash
# usage: check-links.sh <binary> -- fails if the binary links a library outside the OS (e.g. Homebrew xz)
set -euo pipefail
bin=$1
case "$(uname -s)" in
  Darwin) libs=$(otool -L "$bin" | tail -n +2 | awk '{print $1}')
          bad=$(printf '%s\n' "$libs" | grep -vE '^(/usr/lib/|/System/Library/)' || true) ;;
  Linux)  libs=$(ldd "$bin" | awk '{print $1}')
          bad=$(printf '%s\n' "$libs" | grep -vE '^(linux-vdso|/lib.*/ld-linux|lib(c|m|dl|rt|pthread|gcc_s|stdc\+\+)\.so)' || true) ;;
  *) echo "unsupported OS" >&2; exit 4 ;;
esac
if [ -n "$bad" ]; then echo "ERROR: $bin links non-system libraries:" >&2; printf '  %s\n' $bad >&2; exit 3; fi
echo "links OK: $bin"
