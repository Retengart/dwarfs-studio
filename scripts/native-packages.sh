#!/usr/bin/env bash
# Package the same tested executable and notices as the portable archive.
set -euo pipefail
# Release payloads must be readable by users other than the builder.
umask 022
export LC_ALL=C
stage=$(realpath "$1")
out=$(realpath "$2")
name=$3
version=$4
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[1-9][0-9]*)?$ ]]
# Keep SemVer in download names. Native versions must sort before the final release.
native_version=${version/-rc./\~rc.}
arch_version=${version/-rc./rc}
license=MIT
case "$name" in
    dwarfs-studio-system) other=dwarfs-studio-bundled ;;
    dwarfs-studio-bundled) other=dwarfs-studio-system; license='MIT AND GPL-3.0-or-later' ;;
    *) echo "Unexpected edition: $name" >&2; exit 1 ;;
esac
[[ -x $stage/bin/dwarfs-studio && -s $stage/share/doc/dwarfs-studio/LICENSE ]]
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
base="$out/$name-$version-linux-x86_64"
url=https://github.com/Retengart/dwarfs-studio
description="Desktop interface for DwarFS images (${name##*-} edition)"
mkdir -p "$work/root/usr" "$work"/{deb,rpm,arch}
cp -R "$stage/bin" "$stage/share" "$work/root/usr/"
cd "$work"

mkdir root/DEBIAN
[[ $(stat -c %a root/DEBIAN) == 755 ]]
[[ $(stat -c %a root/usr/bin/dwarfs-studio) == 755 ]]
cat >root/DEBIAN/control <<EOF
Package: $name
Version: $native_version-1
Architecture: amd64
Maintainer: DwarFS Studio <Retengart@users.noreply.github.com>
Homepage: $url
Section: utils
Priority: optional
Provides: dwarfs-studio
Conflicts: $other
Depends: libc6 (>= 2.35), libgcc-s1, libxkbcommon0, libxkbcommon-x11-0, libxcb1, libwayland-client0, libvulkan1, fontconfig, bubblewrap, util-linux
Recommends: fuse3, xdg-desktop-portal
Description: $description
EOF
if [[ $name == dwarfs-studio-system ]]; then
    echo 'Suggests: dwarfs' >>root/DEBIAN/control
fi
dpkg-deb --root-owner-group -Zxz --build root "$base.deb"
[[ $(dpkg-deb -f "$base.deb" Package) == "$name" ]]
dpkg-deb -x "$base.deb" deb
rm -r root/DEBIAN

# RPM must not strip the UPX payload. Declare dependencies explicitly because
# scanning a packed executable does not expose the original ELF dependencies.
export STUDIO_ROOT="$work/root"
cat >studio.spec <<EOF
%global __os_install_post %{nil}
%global _build_id_links none
Name: $name
Version: $native_version
Release: 1
Summary: $description
License: $license
URL: $url
AutoReqProv: no
Provides: dwarfs-studio
Conflicts: $other
Requires: glibc >= 2.35, libgcc, libxkbcommon, libxkbcommon-x11, libxcb, libwayland-client, vulkan-loader, fontconfig, bubblewrap, util-linux
Recommends: fuse3, xdg-desktop-portal
%description
$description
%install
mkdir -p "%{buildroot}"
cp -R "\$STUDIO_ROOT/usr" "%{buildroot}/"
%files
%defattr(-,root,root,-)
/usr/bin/dwarfs-studio
/usr/share/applications/*.desktop
/usr/share/kio/servicemenus/*.desktop
/usr/share/mime/packages/*.xml
/usr/share/icons/hicolor/scalable/apps/*.svg
/usr/share/doc/dwarfs-studio
EOF
rpmbuild -bb --define "_dbpath $work/rpmdb" --define "_topdir $work" studio.spec
mv "RPMS/x86_64/$name-$native_version-1.x86_64.rpm" "$base.rpm"
[[ $(rpm --dbpath "$work/rpmdb" -qp --qf '%{NAME}' "$base.rpm") == "$name" ]]
(cd rpm && rpm2cpio "$base.rpm" | cpio -id --quiet --no-absolute-filenames)

cd root
cat >.PKGINFO <<EOF
pkgname = $name
pkgbase = $name
pkgver = $arch_version-1
pkgdesc = $description
url = $url
builddate = ${SOURCE_DATE_EPOCH:-$(date +%s)}
packager = DwarFS Studio
size = $(du -sb usr | cut -f1)
arch = x86_64
license = $license
provides = dwarfs-studio
conflict = $other
EOF
for dep in 'glibc>=2.35' gcc-libs libxkbcommon libxkbcommon-x11 libxcb wayland vulkan-icd-loader fontconfig bubblewrap util-linux; do
    echo "depend = $dep" >>.PKGINFO
done
echo 'optdepend = fuse3: mount images' >>.PKGINFO
echo 'optdepend = xdg-desktop-portal: file dialogs' >>.PKGINFO
if [[ $name == dwarfs-studio-system ]]; then
    echo 'optdepend = dwarfs: image operations require DwarFS tools' >>.PKGINFO
fi
tar --owner=0 --group=0 -cf - .PKGINFO usr |
    bsdtar -cf - --format=mtree --options='!all,use-set,type,uid,gid,mode,time,size,sha256,link' @- |
    gzip -n >.MTREE
tar --owner=0 --group=0 --zstd -cf "$base.pkg.tar.zst" .PKGINFO .MTREE usr
cd ..
bsdtar -xf "$base.pkg.tar.zst" -C arch
cmp root/.PKGINFO arch/.PKGINFO
gzip -t arch/.MTREE
for format in deb rpm arch; do
    test -x "$format/usr/bin/dwarfs-studio"
    diff -qr root/usr "$format/usr"
done
