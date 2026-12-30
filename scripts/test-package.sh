#!/bin/sh
# Test the packages that scripts/package.sh left in a folder: each is unpacked
# in target/package-tests, and its program exports a paper with the engine and
# format dumps of the package and the installed TeX files. On Windows the
# package is installed, which leaves its entry in the list of programs.
#
# Usage: sh scripts/test-package.sh [DIR]   (default: out/)
# POSIX sh.
set -eu
unset CDPATH
cd -- "$(dirname -- "$0")/.."
FROM=$(cd -- "${1:-out}" && pwd -P)
MFW_TEX=$(sh scripts/tex-dir.sh)
export MFW_TEX
# These would stand in for what a package lacks.
unset MFW_ENGINE MFW_DUMPS

rm -rf target/package-tests
mkdir -p target/package-tests/paper
cd target/package-tests
cat > paper/main.tex <<'TEX'
\documentclass{article}
\title{A Packaged Paper}
\begin{document}\maketitle It holds $x^2$.\end{document}
TEX

# try NAME PROGRAM: has the program of the package NAME export the paper.
try() {
    # In full: the AppImage starts its program in another folder.
    "$2" export "$PWD/paper" --main main.tex --out "$PWD/page-$1" --data-dir "$PWD/data-$1"
    grep -q 'A Packaged Paper' "page-$1/index.html"
    grep -q '<math' "page-$1/index.html"
    echo "test-package: $1 works"
}

case "$(uname -s)" in
    Linux)
        dpkg-deb -x "$FROM"/*.deb deb
        try deb deb/usr/bin/maleficium
        appimage=$(echo "$FROM"/*.AppImage)
        "$appimage" --appimage-extract >/dev/null
        try appimage squashfs-root/AppRun ;;
    Darwin)
        mkdir mounted
        hdiutil attach -quiet -nobrowse -readonly -mountpoint "$PWD/mounted" "$FROM"/*.dmg
        cp -R mounted/Maleficium.app .
        # Spotlight may hold it for a moment.
        hdiutil detach -quiet mounted || hdiutil detach -force mounted
        try dmg Maleficium.app/Contents/MacOS/maleficium ;;
    MINGW* | MSYS*)
        # The installer reads its own form of arguments, not the shell's paths.
        setup=$(echo "$FROM"/*-setup.exe)
        MSYS2_ARG_CONV_EXCL='*' "$setup" /S "/D=$(cygpath -w "$PWD")\\installed"
        try nsis installed/maleficium.exe ;;
esac
