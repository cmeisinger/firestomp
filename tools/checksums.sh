#!/bin/sh
# Writes down what is in a package, as the last step of packing it: VERSION, with its number and commit, and
# SHA256SUMS, with the SHA-256 of each file. `firewalker --verify` and the update compare with them.
#
#     sh tools/checksums.sh <the folder that becomes the package>
set -eu

folder=$1
mkdir -p "$(dirname "$0")/../target"
top=$(cd "$(dirname "$0")/.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$top/Cargo.toml" | head -1)
commit=$(git -C "$top" rev-parse --short=7 HEAD)
echo "$version $commit" >"$folder/VERSION"

cd "$folder"
rm -f SHA256SUMS
if command -v sha256sum >/dev/null; then sum=sha256sum; else sum="shasum -a 256"; fi
# Always in the same order, and with the same signs on Windows, where a star would mean a file that is not text.
find . -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort | while IFS= read -r file; do
    # shellcheck disable=SC2086 # a program and its options
    $sum "$file" | sed 's/^\\\{0,1\}\([0-9a-f]*\) [ *]/\1  /'
done >"$top/target/sums"
# One that could not be read would have no line, or an empty one.
[ "$(grep -cE '^[0-9a-f]{64}  .' "$top/target/sums")" = "$(find . -type f | wc -l | tr -d ' ')" ] || {
    echo "Not every file has a checksum." >&2
    exit 1
}
mv "$top/target/sums" SHA256SUMS
