#!/usr/bin/env bash
# Type 2 AppImage, using the same tested UPX executable as the native packages.
set -euo pipefail

stage=$(realpath "$1")
out=$(realpath "$2")
name=$3
version=$4
app=io.github.Retengart.DwarfsStudio
work=$(mktemp -d)
trap 'rm -r -- "$work"' EXIT
dir="$work/AppDir"
mkdir "$dir"
cp -a "$stage" "$dir/usr"
install -m644 "$(dirname "$0")/../packaging/appimage-runtime.LICENSE" \
    "$dir/usr/share/doc/dwarfs-studio/"
ln -s usr/bin/dwarfs-studio "$dir/AppRun"
ln -s "usr/share/icons/hicolor/scalable/apps/$app.svg" "$dir/$app.svg"
ln -s "$app.svg" "$dir/.DirIcon"
# TryExec would hide this entry on hosts without a native installation.
sed '/^TryExec=/d' "$dir/usr/share/applications/$app.desktop" >"$dir/$app.desktop"

image="$work/$name-$version-linux-x86_64.AppImage"
curl --fail --silent --show-error --location --retry 3 --proto '=https' \
    https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    -o "$work/runtime"
(cd "$work" && sha256sum -c <<<"2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  runtime")
mksquashfs "$dir" "$work/fs" -noappend -no-progress -all-root -comp zstd >/dev/null
cat "$work/runtime" "$work/fs" >"$image"
chmod 755 "$image"
# Exercise the runtime's own reader without requiring FUSE on the builder.
(cd "$work" && "$image" --appimage-extract >/dev/null)
diff -qr --no-dereference "$dir" "$work/squashfs-root"
test -x "$work/squashfs-root/AppRun"
cmp "$stage/bin/dwarfs-studio" "$work/squashfs-root/AppRun"
mv "$image" "$out/"
