#!/usr/bin/env bash
# Run only inside a disposable distribution container with /release mounted read-only.
set -euo pipefail
export LC_ALL=C
trap 'echo "Installation check failed at line $LINENO: $BASH_COMMAND" >&2' ERR
format=${1:?expected deb, rpm or arch}
[[ -f /.dockerenv && -d /previous && -d /release && -d /fixtures ]] || { echo "Use a disposable CI container" >&2; exit 1; }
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
install_package() {
    case "$format" in
        deb) apt-get install -y --no-install-recommends "$1" ;;
        rpm) dnf install -y --setopt=tsflags= --setopt=install_weak_deps=False "$1" ;;
        arch) pacman --noconfirm -U "$1" ;;
    esac
}

remove_package() {
    case "$format" in
        deb) apt-get purge -y "$1" ;;
        rpm) rpm -e "$1" ;;
        arch) pacman --noconfirm -R "$1" ;;
    esac
}

installed_version() {
    case "$format" in
        deb) dpkg-query -W -f='${Version}' "$1" ;;
        rpm) rpm -q --qf '%{VERSION}-%{RELEASE}' "$1" ;;
        arch) pacman -Q "$1" | cut -d' ' -f2 ;;
    esac
}

previous=$(</previous/VERSION)
[[ $previous =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
config="$HOME/.config/dwarfs-studio"
for edition in system bundled; do
    other=bundled
    if [[ $edition == bundled ]]; then other=system; fi
    name=dwarfs-studio-$edition
    package=(/release/"$name"-*-linux-x86_64."$ext")
    rival=(/release/dwarfs-studio-"$other"-*-linux-x86_64."$ext")
    [[ ${#package[@]} == 1 && -s ${package[0]} && ${#rival[@]} == 1 && -s ${rival[0]} ]]
    version=${package[0]#"/release/$name-"}
    version=${version%-linux-x86_64.*}
    [[ $version =~ ^([0-9]+\.[0-9]+\.[0-9]+)(-rc\.([1-9][0-9]*))?$ && $version != "$previous" ]]
    final=${BASH_REMATCH[1]}
    rc=${BASH_REMATCH[3]}
    expected="$version-1"
    if [[ -n $rc ]]; then
        # A normal system update must replace the candidate with the final package.
        expected="$final~rc.$rc-1"
        case "$format" in
            deb) dpkg --compare-versions "$expected" lt "$final-1" ;;
            rpm) [[ $(rpm --eval "%{lua:print(rpm.vercmp('$expected', '$final-1'))}") == -1 ]] ;;
            arch)
                expected="${final}rc$rc-1"
                [[ $(vercmp "$expected" "$final-1") == -1 ]] ;;
        esac
    fi
    # Keep clean installation coverage separate from an in-place upgrade.
    sleep 1
    install_package "${package[0]}"
    [[ $(installed_version "$name") == "$expected" ]]
    for dir in /previous /previous/rc; do
        from=$previous
        installed="$previous-1"
        if [[ $dir == /previous/rc ]]; then
            [[ -d $dir ]] || continue
            from=$(<"$dir/VERSION")
            [[ -z $rc && $from =~ ^([0-9]+\.[0-9]+\.[0-9]+)-rc\.([1-9][0-9]*)$ ]]
            [[ ${BASH_REMATCH[1]} == "$final" ]]
            installed="$final~rc.${BASH_REMATCH[2]}-1"
            if [[ $format == arch ]]; then installed="${final}rc${BASH_REMATCH[2]}-1"; fi
        fi
        sleep 1
        remove_package "$name"
        test ! -e "$binary"
        sleep 1
        install_package "$dir/$name-$from-linux-x86_64.$ext"
        [[ $(installed_version "$name") == "$installed" ]]
        mkdir -p "$config"
        install -m600 /fixtures/{library,queue}.json "$config/"
        sha256sum "$config"/{library,queue}.json >/tmp/settings.sha256
        sleep 1
        install_package "${package[0]}"
        [[ $(installed_version "$name") == "$expected" ]]
        sha256sum --check /tmp/settings.sha256
        for file in "$config"/{library,queue}.json; do
            [[ $(stat -c %a "$file") == 600 ]]
        done
        echo "Verified $name upgrade from $from to $version with profile and pending jobs intact"
    done
    case "$format" in
        deb) conflict=(apt-get --simulate --no-remove install "${rival[0]}") ;;
        rpm) conflict=(rpm --test -i "${rival[0]}") ;;
        arch) conflict=(pacman --noconfirm -U "${rival[0]}") ;;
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
    grep -Fq "Microsoft Corporation, Daan Leijen" "$doc/docs/appimage-notices.md"
    test -s "$icon"
    test -s "$mime"
    menus=(/usr/share/kio/servicemenus/dwarfs-studio-{compare,image,folder}.desktop)
    for menu in "${menus[@]}"; do
        test -x "$menu"
        grep -q '^Exec=dwarfs-studio ' "$menu"
    done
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
    remove_package "$name"
    for path in "$binary" "$desktop" "$mime" "$icon" "$doc" "${menus[@]}"; do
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
