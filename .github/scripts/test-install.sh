#!/usr/bin/env bash
# Run only inside a disposable distribution container with /release mounted read-only.
set -euo pipefail
export LC_ALL=C
trap 'echo "Installation check failed at line $LINENO: $BASH_COMMAND" >&2' ERR
format=${1:?expected deb, rpm or arch}
tools=(diffutils desktop-file-utils shared-mime-info hicolor-icon-theme gtk-update-icon-cache)
case "$format" in
    deb)
        export DEBIAN_FRONTEND=noninteractive
        # Minimal images exclude /usr/share/doc/* but leave empty directories.
        echo 'path-include=/usr/share/doc/dwarfs-studio/*' > /etc/dpkg/dpkg.cfg.d/zz-studio-docs
        apt-get update
        apt-get install -y --no-install-recommends "${tools[@]}"
        ext=deb ;;
    rpm)
        dnf install -y --setopt=install_weak_deps=False "${tools[@]}"
        ext=rpm ;;
    arch)
        # Override the container's NoExtract rule only for Studio notices.
        sed -i '/^\[options\]/,/^\[.*\]/ { /^NoExtract[[:space:]]*=/s|$| !usr/share/doc/dwarfs-studio/*|; }' /etc/pacman.conf
        pacman -Syu --noconfirm --needed "${tools[@]}"
        ext=pkg.tar.zst ;;
    *) exit 2 ;;
esac

app=io.github.Retengart.DwarfsStudio
theme=/usr/share/icons/hicolor
desktop=/usr/share/applications/$app.desktop
icon=$theme/scalable/apps/$app.svg
mime=/usr/share/mime/packages/$app.xml
binary=/usr/bin/dwarfs-studio
doc=/usr/share/doc/dwarfs-studio
for edition in system bundled; do
    other=bundled
    if [[ $edition == bundled ]]; then other=system; fi
    name=dwarfs-studio-$edition
    package=(/release/"$name"-*-linux-x86_64."$ext")
    rival=(/release/dwarfs-studio-"$other"-*-linux-x86_64."$ext")
    [[ ${#package[@]} == 1 && -s ${package[0]} && ${#rival[@]} == 1 && -s ${rival[0]} ]]
    # Cache triggers can compare mtimes at whole-second resolution. Keep each
    # transaction in a later second without refreshing the caches ourselves.
    sleep 1
    echo "Installing $name and testing conflict with $other"
    case "$format" in
        deb)
            apt-get install -y --no-install-recommends "${package[0]}"
            conflict=(apt-get --simulate --no-remove install "${rival[0]}") ;;
        rpm)
            dnf install -y --setopt=tsflags= --setopt=install_weak_deps=False "${package[0]}"
            conflict=(rpm --test -i "${rival[0]}") ;;
        arch)
            pacman --noconfirm -U "${package[0]}"
            conflict=(pacman --noconfirm -U "${rival[0]}") ;;
    esac
    # An unrelated package-manager failure must not count as a conflict.
    if "${conflict[@]}" >/tmp/conflict.log 2>&1; then
        echo "Unexpectedly accepted both editions" >&2
        exit 1
    fi
    echo "Checking conflict and installed files for $name"
    if ! grep -Fq "$name" /tmp/conflict.log || ! grep -Eiq 'conflict|remov' /tmp/conflict.log; then
        cat /tmp/conflict.log >&2
        exit 1
    fi
    test -x "$binary"
    cmp "$binary" "/release/$name"-*-linux-x86_64.bin
    test -s "$doc/LICENSE"
    test -s "$icon"
    test -s "$mime"
    desktop-file-validate "$desktop"
    grep -Fxq "Icon=$app" "$desktop"
    grep -Fxq 'Exec=dwarfs-studio %f' "$desktop"
    # Check the package-manager triggers before invoking any manual refresh.
    grep -F 'application/x-dwarfs=' /usr/share/applications/mimeinfo.cache | grep -F "$app.desktop"
    for suffix in dwarfs dwfs; do
        grep -F "application/x-dwarfs:*.$suffix" /usr/share/mime/globs2
    done
    grep -aFq "$app" "$theme/icon-theme.cache"

    sleep 1
    echo "Removing $name"
    case "$format" in
        deb) apt-get purge -y "$name" ;;
        rpm) rpm -e "$name" ;;
        arch) pacman --noconfirm -R "$name" ;;
    esac
    for path in "$binary" "$desktop" "$mime" "$icon" "$doc"; do
        [[ ! -e $path ]] || { echo "Left behind: $path" >&2; exit 1; }
    done
    for cache in /usr/share/applications/mimeinfo.cache "$theme/icon-theme.cache"; do
        if [[ -f $cache ]] && grep -aFq "$app" "$cache"; then
            echo "Stale registration in $cache" >&2
            exit 1
        fi
    done
    if grep -Fq 'application/x-dwarfs:*.' /usr/share/mime/globs2; then
        echo 'Stale MIME glob' >&2
        exit 1
    fi
done
