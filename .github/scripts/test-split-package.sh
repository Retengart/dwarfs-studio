#!/usr/bin/env bash
# Exercise the artifact boundary with tiny stand-ins for the Docker builds.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
mkdir "$work"/{scripts,packaging}
cp scripts/package.sh "$work/scripts/"
cd "$work"
touch mise.toml packaging/linux-x86_64.Dockerfile
cat >scripts/build.sh <<'EOF'
#!/usr/bin/env bash
set -eu
[[ $2 == --pgo ]]
mkdir -p dist/bin
name=dwarfs-studio
if [[ $1 == bundled ]]; then name+=-bundled; fi
echo "$1" >"dist/bin/$name"
EOF
cat >scripts/portable-build.sh <<'EOF'
#!/usr/bin/env bash
echo "$*" >>"$TRACE"
EOF
cp /usr/bin/true scripts/dwarfs.sh
chmod +x scripts/*.sh
git init -q
git add .
git -c user.name=test -c user.email=test@example.com -c commit.gpgsign=false commit -qm fixture
export TRACE="$work/trace"
unset RELEASE_TAG PRIOR_COMMIT
cargo() {
    if [[ $1 == metadata ]]; then
        echo '{"packages":[{"version":"1.0.0-rc.1"}],"target_directory":"/dev/null"}'
    else
        [[ $1 == fetch ]]
    fi
}
docker() { [[ $1 == build ]]; }
# Stop when assembly reaches the UPX notices, after checking every input.
mise() { echo reached >"$TRACE.gate"; return 1; }
export -f cargo docker mise
check_gate() {
    local expected=$1
    shift
    echo blocked >"$TRACE.gate"
    if scripts/package.sh "$@" >log 2>&1 || [[ $(<"$TRACE.gate") != "$expected" ]]; then
        cat log >&2
        echo "Expected $expected for $*" >&2
        exit 1
    fi
}
check_gate blocked --build-edition ../../invalid
(umask 077; TZ=Asia/Tokyo scripts/package.sh --build-edition system)
scripts/package.sh --build-edition bundled
check_gate blocked --assemble
TZ=UTC scripts/package.sh --rebuild-source
printf '\n--features bundled\n' | cmp - "$TRACE"
check_gate reached --assemble
echo damaged >>dist/rebuild/source.sha256
check_gate blocked --assemble
scripts/package.sh --rebuild-source
mv dist/pgo/system/manifest original
ln -s "$work/original" dist/pgo/system/manifest
check_gate blocked --assemble
unlink dist/pgo/system/manifest
mv original dist/pgo/system/manifest
echo damaged >>dist/pgo/system/dwarfs-studio
check_gate blocked --assemble
mkdir dist/previous
PRIOR_COMMIT=$(git rev-parse HEAD)
export PRIOR_COMMIT GITHUB_EVENT_NAME=pull_request
(
    cd dist/previous
    echo "# commit $PRIOR_COMMIT" >SHA256SUMS
    for edition in system bundled; do
        echo "$edition" >"dwarfs-studio-$edition-1.0.0-rc.1-linux-x86_64.bin"
    done
    sha256sum -- *.bin >>SHA256SUMS
)
GITHUB_EVENT_NAME=push check_gate blocked --import-edition system
scripts/package.sh --import-edition system
check_gate blocked --assemble
scripts/package.sh --import-edition bundled
unlink dist/rebuild/source.sha256
check_gate reached --assemble
RELEASE_TAG=v1.0.0-rc.1 check_gate blocked --assemble
GITHUB_EVENT_NAME=push check_gate blocked --assemble
echo damaged >>dist/previous/dwarfs-studio-system-1.0.0-rc.1-linux-x86_64.bin
check_gate blocked --import-edition system
